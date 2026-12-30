//! Per-session application keyboard flags, mirroring kittyKeyboardRuntime.ts.
mod line_feeds;
use alacritty_terminal::term::TermMode;
use vte::{Params, Parser, Perform};

#[derive(Default)]
struct Screen {
    flags: u16,
    saved: std::collections::VecDeque<u16>,
}

#[derive(Default)]
struct Screens {
    prompt: super::osc133::Tracker,
    line_feeds: line_feeds::DispatchTags,
    downward: line_feeds::DispatchTags,
    graphics: super::images::Reports,
    cwd_report: Option<String>,
    enhanced: bool,
    light: bool,
    watch_scheme: bool,
    output: super::output_history::OutputHistory,
    normal: Screen,
    alternate: Screen,
    alternate_active: bool,
    replies: Vec<String>,
}

impl Screens {
    fn scheme_report(&self) -> String {
        let scheme = if self.light { 2 } else { 1 };
        format!("\x1b[?997;{scheme}n")
    }

    fn active(&mut self) -> &mut Screen {
        if self.alternate_active {
            &mut self.alternate
        } else {
            &mut self.normal
        }
    }
}

impl Perform for Screens {
    fn osc_dispatch(&mut self, params: &[&[u8]], bell: bool) {
        self.prompt.osc(params, bell);
        if params.first().copied() == Some(b"7".as_slice()) {
            // VTE can truncate parameter lists at 16. Never trust a partial directory.
            if params.len() >= 16 || params.iter().map(|p| p.len()).sum::<usize>() > 8192 {
                self.cwd_report = Some(String::new());
            } else {
                let data = params[1..].join(&b';');
                self.cwd_report = Some(String::from_utf8(data).unwrap_or_default());
            }
        }
        self.output.control_boundary();
    }
    fn hook(&mut self, _: &Params, _: &[u8], _: bool, _: char) {
        self.prompt.interrupt_st();
        self.output.control_boundary();
    }
    fn print(&mut self, c: char) {
        self.prompt.print();
        self.output.print(c);
    }
    fn execute(&mut self, byte: u8) {
        self.prompt.interrupt_st();
        if matches!(byte, 0x0a..=0x0c) {
            self.line_feeds.record(false);
        }
        self.output.execute(byte);
    }

    fn csi_dispatch(
        &mut self,
        params: &Params,
        intermediates: &[u8],
        ignore: bool,
        instruction: char,
    ) {
        self.prompt.interrupt_st();
        if ignore {
            return;
        }
        if intermediates.is_empty() && matches!(instruction, 'B' | 'e') {
            self.downward.record(instruction == 'e');
        }
        self.output.control(params, intermediates, instruction);
        if let Some(report) = self.graphics.control(params, intermediates, instruction) {
            self.replies.push(report);
        }
        let mut parameters = params
            .iter()
            .map(|values| values.first().copied().unwrap_or_default());
        let first = parameters.next().unwrap_or_default();
        if intermediates == b"?" && matches!(instruction, 'h' | 'l')
            && params.iter().flatten().any(|v| *v == 2031)
        {
            self.watch_scheme = instruction == 'h';
        }
        let enhanced = self.enhanced;
        let operand = if enhanced { first & 31 } else { first };
        match (intermediates, instruction) {
            (b"?", 'h' | 'l')
                if params
                    .iter()
                    .flatten()
                    .any(|value| matches!(value, 47 | 1047 | 1049)) =>
            {
                self.alternate_active = instruction == 'h';
            }
            (b"?", 'n') if first == 996 => {
                self.replies.push(self.scheme_report());
            }
            (b"?", 'u') => {
                let flags = self.active().flags;
                self.replies.push(format!("\x1b[?{flags}u"));
            }
            (b"=", 'u') => {
                let current = &mut self.active().flags;
                *current = match parameters.next() {
                    Some(2) => *current | operand,
                    Some(3) => *current & !operand,
                    _ => operand,
                };
            }
            (b">", 'u') => {
                let screen = self.active();
                if screen.saved.len() == (if enhanced { 32 } else { 16 }) {
                    screen.saved.pop_front();
                }
                screen.saved.push_back(screen.flags);
                screen.flags = operand;
            }
            (b"<", 'u') => {
                let screen = self.active();
                let count = usize::from(first.max(1));
                screen.flags = if count > screen.saved.len() {
                    screen.saved.clear();
                    0
                } else {
                    screen.saved.truncate(screen.saved.len() - count + 1);
                    screen.saved.pop_back().unwrap_or_default()
                };
                if !enhanced && screen.saved.is_empty() {
                    screen.flags = 0;
                }
            }
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if intermediates.is_empty() && matches!(byte, b'D' | b'E') {
            self.line_feeds.record(true);
        }
        if !ignore && intermediates.is_empty() {
            self.prompt.escape(byte);
            self.output.escape(byte);
        }
        if !ignore && intermediates.is_empty() && byte == b'c' {
            self.graphics.reset();
            self.watch_scheme = false;
            self.normal = Screen::default();
            self.alternate = Screen::default();
            self.alternate_active = false;
        }
    }
}

#[derive(Default)]
pub(super) struct Negotiation {
    parser: Parser,
    screens: Screens,
}

impl Negotiation {
    pub(super) fn prompt(&self) -> &super::osc133::Tracker {
        &self.screens.prompt
    }

    pub(super) fn prompt_mut(&mut self) -> &mut super::osc133::Tracker {
        &mut self.screens.prompt
    }

    pub(super) fn take_c0_line_feed(&mut self) -> bool {
        self.screens.line_feeds.take_default()
    }

    pub(super) fn take_cursor_down(&mut self) -> bool {
        self.screens.downward.take_default()
    }

    pub(super) fn graphics(&mut self) -> &mut super::images::Reports {
        &mut self.screens.graphics
    }

    pub(super) fn update_scheme(&mut self, light: bool, proxy: &super::TermEventProxy) {
        if std::mem::replace(&mut self.screens.light, light) != light && self.screens.watch_scheme {
            proxy.push(super::TerminalSideEvent::PtyWrite(self.screens.scheme_report()));
        }
    }

    pub(super) fn sync_output_cursor(
        &mut self,
        row: usize,
        col: usize,
        text: String,
        wrapped: bool,
    ) {
        self.screens.output.sync_cursor(row, col, text, wrapped);
    }
    pub(super) fn reset_session(&mut self) {
        let light = self.screens.light;
        *self = Self::new(self.screens.enhanced);
        self.screens.light = light;
    }
    pub(super) fn resize_output(&mut self, cols: usize, rows: usize) {
        self.screens.output.resize(cols, rows);
    }
    pub(super) fn output_rows(
        &mut self,
    ) -> Option<std::sync::Arc<super::history_preview::SavedRows>> {
        self.screens.output.preview()
    }

    pub(super) fn new(enhanced: bool) -> Self {
        Self {
            screens: Screens {
                enhanced,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    pub(super) fn take_cwd_report(&mut self) -> Option<String> {
        self.screens.cwd_report.take()
    }

    pub(super) fn feed(&mut self, bytes: &[u8], mut reply: impl FnMut(String)) {
        self.screens.output.begin_chunk();
        self.parser.advance(&mut self.screens, bytes);
        self.screens.replies.drain(..).for_each(&mut reply);
    }

    pub(super) fn mode(&self) -> TermMode {
        let flags = if self.screens.alternate_active {
            self.screens.alternate.flags
        } else {
            self.screens.normal.flags
        };
        let mut mode = TermMode::empty();
        for (bit, flag) in [
            (1, TermMode::DISAMBIGUATE_ESC_CODES),
            (2, TermMode::REPORT_EVENT_TYPES),
            (4, TermMode::REPORT_ALTERNATE_KEYS),
            (8, TermMode::REPORT_ALL_KEYS_AS_ESC),
            (16, TermMode::REPORT_ASSOCIATED_TEXT),
        ] {
            mode.set(flag, flags & bit != 0);
        }
        mode
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_parsers_reply_to_split_queries_and_keep_separate_screen_state() {
        for enhanced in [false, true] {
            let mut keyboard = Negotiation::new(enhanced);
            let mut replies = Vec::new();
            for &byte in b"\x1b[?u\x1b[=4u\x1b[>1u\x1b[<u\x1b[?u\x1b[?1049h\x1b[?u" {
                keyboard.feed(&[byte], |s| replies.push(s));
            }
            assert_eq!(
                replies,
                [
                    "\x1b[?0u",
                    if enhanced { "\x1b[?4u" } else { "\x1b[?0u" },
                    "\x1b[?0u"
                ]
            );
        }
    }
}

#[cfg(test)]
mod output_oracle {
    use super::*;
    // Captured getLines() results from the original terminalOutputHistory.test.ts.
    #[test]
    fn captured_rows_match_the_original_output_history_traces() {
        let mut mismatches = vec![];
        for (i, fixture) in include_str!("../../testdata/output-history-cases.jsonl")
            .lines()
            .enumerate()
        {
            let case: serde_json::Value = serde_json::from_str(fixture).unwrap();
            let mut keyboard = Negotiation::default();
            let (mut cols, mut rows) = (1_000_000, 1_000_000);
            for action in case["actions"].as_array().unwrap() {
                match action[0].as_str().unwrap() {
                    "append" => keyboard.feed(action[1].as_str().unwrap().as_bytes(), |_| {}),
                    "setViewportRows" => {
                        rows = action[1].as_u64().unwrap() as usize;
                        keyboard.resize_output(cols, rows);
                    }
                    "setViewportCols" => {
                        cols = action[1].as_u64().unwrap() as usize;
                        keyboard.resize_output(cols, rows);
                    }
                    other => panic!("unknown source action {other}"),
                }
            }
            let got = keyboard.screens.output.retained_text();
            if serde_json::json!(got) != case["expected"] {
                mismatches.push(format!(
                    "source trace {} actual {got:?} expected {}",
                    i + 1,
                    case["expected"]
                ));
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }
}
