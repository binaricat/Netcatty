use super::*;

/// OSC desktop notification emitted by remote programs (OSC 9 / 777 / 99).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OscNotification {
    pub title: Option<String>,
    pub body: String,
}

pub(super) static CLIPBOARD_LOAD_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
pub struct ClipboardLoadRequest {
    pub id: u64,
    pub format: Arc<dyn Fn(&str) -> String + Send + Sync>,
}

impl std::fmt::Debug for ClipboardLoadRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipboardLoadRequest").field("id", &self.id).finish()
    }
}

impl PartialEq for ClipboardLoadRequest {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for ClipboardLoadRequest {}

#[derive(Clone)]
pub struct Osc52ReadPrompt {
    pub id: u64,
    pub(crate) format: Arc<dyn Fn(&str) -> String + Send + Sync>,
}

impl std::fmt::Debug for Osc52ReadPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Osc52ReadPrompt").field("id", &self.id).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedUrl {
    pub uri: String,
    pub is_osc8: bool,
    pub col_range: Option<Range<usize>>,
}

/// Visible link decoration, with an exclusive end column on the final row.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(crate) struct HoverSpan {
    pub first_row: usize,
    pub last_row: usize,
    pub first_col: usize,
    pub end_col: usize,
}

impl HoverSpan {
    pub fn single(row: usize, columns: Range<usize>) -> Self {
        Self { first_row: row, last_row: row, first_col: columns.start, end_col: columns.end }
    }

    pub fn columns(self, row: usize, width: usize) -> Option<Range<usize>> {
        if !(self.first_row..=self.last_row).contains(&row) {
            return None;
        }
        let start = if row == self.first_row { self.first_col } else { 0 };
        let end = if row == self.last_row { self.end_col.min(width) } else { width };
        (start < end).then_some(start..end)
    }
}

/// Identity of one clickable occurrence, independent of which wrapped row was hit.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct LinkActivation {
    pub uri: String,
    pub is_osc8: bool,
    pub start: Point,
    pub end: Point,
}

/// Side-channel events extracted from terminal output streams.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Osc7337ExternalEditorRequest {
    pub editor_label: String,
    pub remote_path: String,
    pub host_label: String,
    pub origin: Option<Osc7337Origin>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Osc7337Decision {
    Deny,
    AllowOnce,
    AlwaysTrust,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalSideEvent {
    CommandFinished,
    AgentBanner(&'static str),
    PromptHost(Option<String>, bool),
    Title(String),
    ResetTitle,
    Cwd(String),
    Hyperlink { url: String },
    Osc7337ExternalEditor { payload: String },
    ClipboardStore(String),
    ClipboardLoad(ClipboardLoadRequest),
    Notification(OscNotification),
    Bell,
    PtyWrite(String),
    ColorQuery(ProgramColorQuery),
}

/// Simple `Dimensions` implementation for constructing & resizing `alacritty_terminal::Term`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermDimensions {
    pub cols: usize,
    pub rows: usize,
}

impl TermDimensions {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols: cols.max(2),
            rows: rows.max(1),
        }
    }
}

impl Dimensions for TermDimensions {
    fn total_lines(&self) -> usize {
        self.rows
    }

    fn screen_lines(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> usize {
        self.cols
    }
}

/// `alacritty_terminal::event::EventListener` capturing titles, clipboard, and PTY replies.
#[derive(Clone)]
pub struct TermEventProxy {
    pub(super) color_queries:Arc<program_colors::PendingQueries>,
    pub(super) events: Arc<Mutex<VecDeque<TerminalSideEvent>>>,
    pub(super) dirty: Arc<AtomicBool>,
}

impl TermEventProxy {
    pub(super) fn new(events: Arc<Mutex<VecDeque<TerminalSideEvent>>>, dirty: Arc<AtomicBool>) -> Self {
        Self { events, dirty, color_queries:Arc::default() }
    }

    pub(super) fn push(&self, ev: TerminalSideEvent) {
        let mut q = self.events.lock();
        if q.len() >= 256 {
            q.pop_front();
        }
        q.push_back(ev);
        self.dirty.store(true, Ordering::Release);
    }
}

impl EventListener for TermEventProxy {
    fn send_event(&self, event: AlacrittyEvent) {
        match event {
            AlacrittyEvent::ColorRequest(i,format)=>self.color_queries.add(i,format),
            AlacrittyEvent::Title(t) => self.push(TerminalSideEvent::Title(t)),
            AlacrittyEvent::ResetTitle => self.push(TerminalSideEvent::ResetTitle),
            AlacrittyEvent::ClipboardStore(ClipboardType::Clipboard, text) => {
                self.push(TerminalSideEvent::ClipboardStore(text));
            }
            AlacrittyEvent::ClipboardLoad(ClipboardType::Clipboard, format) => {
                let id = CLIPBOARD_LOAD_SEQ.fetch_add(1, Ordering::Relaxed);
                self.push(TerminalSideEvent::ClipboardLoad(ClipboardLoadRequest { id, format }));
            }
            AlacrittyEvent::Bell => self.push(TerminalSideEvent::Bell),
            AlacrittyEvent::PtyWrite(text) => self.push(TerminalSideEvent::PtyWrite(text)),
            AlacrittyEvent::Wakeup => {
                self.dirty.store(true, Ordering::Release);
            }
            _ => {}
        }
    }
}

/// Incremental OSC scanner extracting OSC 7 (CWD), OSC 8 (Hyperlinks), and OSC 9/777/99
/// (Desktop Notifications) even across split byte chunks.
#[derive(Default)]
pub(super) struct OscPreScanner {
    pub(super) state: OscScanState,
    pub(super) buf: Vec<u8>,
    pub(super) osc99: osc99::Osc99Assembler,
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum OscScanState {
    #[default]
    Ground,
    Esc,
    OscBody,
    OscEsc,
}

impl OscPreScanner {
    pub(super) fn feed(&mut self, bytes: &[u8], out: &mut Vec<TerminalSideEvent>) {
        for &b in bytes {
            match self.state {
                OscScanState::Ground => {
                    if b == 0x1b {
                        self.state = OscScanState::Esc;
                    }
                }
                OscScanState::Esc => {
                    if b == b']' {
                        self.buf.clear();
                        self.state = OscScanState::OscBody;
                    } else {
                        self.state = OscScanState::Ground;
                    }
                }
                OscScanState::OscBody => {
                    if b == 0x07 {
                        self.finish(out);
                        self.state = OscScanState::Ground;
                    } else if b == 0x1b {
                        self.state = OscScanState::OscEsc;
                    } else if self.buf.len() < 8192 {
                        self.buf.push(b);
                    }
                }
                OscScanState::OscEsc => {
                    if b == b'\\' {
                        self.finish(out);
                    }
                    self.state = OscScanState::Ground;
                }
            }
        }
    }

    pub(super) fn finish(&mut self, out: &mut Vec<TerminalSideEvent>) {
        let Ok(raw) = std::str::from_utf8(&self.buf) else {
            self.buf.clear();
            return;
        };
        if let Some(rest) = raw.strip_prefix("7;") {
            if let Some(path) = parse_osc7_cwd(rest) {
                out.push(TerminalSideEvent::Cwd(path));
            }
        } else if let Some(rest) = raw.strip_prefix("8;") {
            // Format: 8;<params>;<uri>
            if let Some((_, uri)) = rest.split_once(';') {
                if !uri.is_empty() {
                    out.push(TerminalSideEvent::Hyperlink {
                        url: uri.to_string(),
                    });
                }
            }
        } else if raw.strip_prefix("133;").is_some_and(|rest| matches!(rest.split(';').next(), Some("D" | "A"))) {
            out.push(TerminalSideEvent::CommandFinished);
        } else if let Some(rest) = raw.strip_prefix("9;") {
            if let Some(note) = osc99::parse_osc9_payload(rest) {
                out.push(TerminalSideEvent::Notification(note));
            }
        } else if let Some(rest) = raw.strip_prefix("777;") {
            if let Some(note) = osc99::parse_osc777_payload(rest) {
                out.push(TerminalSideEvent::Notification(note));
            }
        } else if let Some(rest) = raw.strip_prefix("7337;") {
            if rest.len() <= 4096 && rest.starts_with("open-editor;") {
                out.push(TerminalSideEvent::Osc7337ExternalEditor { payload: rest.to_owned() });
            }
        } else if let Some(rest) = raw.strip_prefix("99;") {
            if let Some(note) = self.osc99.consume(rest, Instant::now()) {
                out.push(TerminalSideEvent::Notification(note));
            }
        }
        self.buf.clear();
    }
}

/// Parse an OSC 7 `file://host/path` payload into a decoded local/remote path.
pub fn parse_osc7_cwd(uri: &str) -> Option<String> {
    let trimmed = uri.trim();
    if let Some(after_scheme) = trimmed.strip_prefix("file://") {
        let path_start = after_scheme.find('/')?;
        let raw_path = &after_scheme[path_start..];
        return Some(percent_decode(raw_path));
    }
    if trimmed.starts_with('/') {
        return Some(trimmed.to_string());
    }
    None
}

pub(super) fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Snapshot of a single visible cell for GPUI painting.
#[derive(Debug, Clone)]
pub struct RenderCell {
    pub combining: Option<Box<[char]>>,
    pub underline_color: Option<AnsiColor>,
    pub fg: AnsiColor,
    pub bg: AnsiColor,
    pub c: char,
    pub flags: CellFlags,
    pub has_ansi_color: bool,
    pub has_hyperlink: bool,
}

impl RenderCell {
    pub fn append_text(&self, text: &mut String) {
        text.push(self.c);
        if let Some(extra) = self.combining.as_deref() { text.extend(extra); }
    }

    pub(crate) fn blank_without_decoration(&self) -> bool {
        self.c==' ' && self.combining.is_none()
            && !self.flags.intersects(CellFlags::ALL_UNDERLINES | CellFlags::STRIKEOUT)
    }
}

/// Snapshot of a visible viewport row for zero-lock GPUI painting.
#[derive(Debug, Clone)]
pub struct RenderRow {
    pub line_index: i32,
    pub cells: Vec<RenderCell>,
    pub timestamp: Option<String>,
}

/// Complete renderable frame snapshot produced by `TerminalEngine::snapshot()`.
#[derive(Debug, Clone)]
pub struct TerminalRenderSnapshot {
    pub(crate) image_spans: Vec<images::Span>,
    pub(crate) history_generation:u64,
    pub(crate) search_top: i64,
    pub(crate) search_rows: Vec<i64>,
    pub cols: usize,
    pub rows: usize,
    pub display_offset: usize,
    pub history_size: usize,
    pub cursor_col: usize,
    pub cursor_row: usize,
    pub cursor_visible: bool,
    pub cursor_shape:CursorShape,
    pub(crate) palette_overrides:Vec<(usize,vte::ansi::Rgb)>,
    pub alt_screen: bool,
    pub bracketed_paste: bool,
    pub app_cursor: bool,
    pub sgr_mouse: bool,
    pub mouse_mode: bool,
    pub visible_rows: Vec<RenderRow>,
    pub selection_ranges: Vec<(usize, Range<usize>)>,
    pub has_selection:bool,
    /// True when output pressure is actively shedding keyword-highlight regex scans (`04d3-063`).
    pub degrade_keyword_highlight: bool,
}

/// Maximum retained entries in `LineTimestamps` matching Electron
/// `MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES = 4096` (`terminalLineTimestamps.ts`, `04d3-047`).
pub const MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES: usize = 4096;

/// Compact sorted `(abs_line, unix_seconds)` ring buffer replacing `BTreeMap<i64, DateTime<Local>>`
/// (16 bytes/entry, zero per-node heap allocations, O(1) amortized append and front prune).
#[derive(Default)]
pub(super) struct LineTimestamps(pub(super) VecDeque<(i64, i64)>);

impl LineTimestamps {
    pub(super) fn new() -> Self {
        Self(VecDeque::new())
    }

    pub(super) fn prune_before(&mut self, first_retained: i64) {
        while self.0.front().is_some_and(|&(line, _)| line < first_retained) {
            self.0.pop_front();
        }
    }

    pub(super) fn insert_if_absent(&mut self, abs_line: i64, unix_secs: i64) {
        if self.0.back().is_none_or(|&(last, _)| abs_line > last) {
            self.0.push_back((abs_line, unix_secs));
            self.compact_if_over_cap();
            return;
        }
        if let Err(idx) = self.0.binary_search_by_key(&abs_line, |&(l, _)| l) {
            self.0.insert(idx, (abs_line, unix_secs));
            self.compact_if_over_cap();
        }
    }

    /// Enforce `MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES` by compacting consecutive
    /// entries sharing the same second (keeping the first line of each second
    /// transition plus the latest entry), and dropping oldest entries if still
    /// above the cap (`04d3-047`).
    pub(super) fn compact_if_over_cap(&mut self) {
        if self.0.len() <= MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES {
            return;
        }
        let newest = self.0.back().copied();
        let mut compacted = VecDeque::with_capacity(MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES);
        let mut last_sec: Option<i64> = None;
        for (line, sec) in self.0.drain(..) {
            if last_sec != Some(sec) {
                compacted.push_back((line, sec));
                last_sec = Some(sec);
            }
        }
        if let Some(tail) = newest {
            if compacted.back().is_none_or(|&(l, _)| l != tail.0) {
                compacted.push_back(tail);
            }
        }
        while compacted.len() > MAX_TERMINAL_LINE_TIMESTAMP_ENTRIES {
            compacted.pop_front();
        }
        self.0 = compacted;
    }

    /// Rebase timestamp line indices when terminal column width changes and
    /// scrollback reflows (`04d3-047`). Shifts entries by the history delta
    /// and clamps/prunes entries outside the live retained buffer range.
    pub(super) fn rebase_after_cols_change(
        &mut self,
        delta_lines: i64,
        first_retained: i64,
        last_valid: i64,
    ) {
        if self.0.is_empty() {
            return;
        }
        let mut next = VecDeque::with_capacity(self.0.len());
        for (line, sec) in self.0.drain(..) {
            let shifted = line + delta_lines;
            if shifted >= first_retained && shifted <= last_valid {
                if next.back().is_none_or(|&(prev, _)| shifted > prev) {
                    next.push_back((shifted, sec));
                }
            }
        }
        self.0 = next;
    }

    pub(super) fn insert(&mut self, abs_line: i64, unix_secs: i64) {
        if self.0.back().is_none_or(|&(last, _)| abs_line > last) {
            self.0.push_back((abs_line, unix_secs));
            return;
        }
        match self.0.binary_search_by_key(&abs_line, |&(l, _)| l) {
            Ok(idx) => self.0[idx].1 = unix_secs,
            Err(idx) => self.0.insert(idx, (abs_line, unix_secs)),
        }
    }

    pub(super) fn split_off(&mut self, first_line: i64) -> Vec<(i64, i64)> {
        let idx = self.0.partition_point(|&(l, _)| l < first_line);
        self.0.split_off(idx).into_iter().collect()
    }

    pub(super) fn get(&self, abs_line: i64) -> Option<i64> {
        self.0
            .binary_search_by_key(&abs_line, |&(l, _)| l)
            .ok()
            .map(|idx| self.0[idx].1)
    }

    pub(super) fn retain_from(&mut self, first_screen_line: i64) {
        self.prune_before(first_screen_line);
        self.0.shrink_to_fit();
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.0.clear();
    }

    #[cfg(test)]
    pub(super) fn keys(&self) -> impl Iterator<Item = &i64> {
        self.0.iter().map(|(k, _)| k)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.0.len()
    }

    #[cfg(test)]
    pub(super) fn contains_key(&self, key: &i64) -> bool {
        self.get(*key).is_some()
    }
}

#[cfg(test)]
impl std::ops::Index<&i64> for LineTimestamps {
    type Output = i64;
    fn index(&self, key: &i64) -> &Self::Output {
        let idx = self
            .0
            .binary_search_by_key(key, |&(l, _)| l)
            .expect("line timestamp present");
        &self.0[idx].1
    }
}

