//! Keep the prompt tail and the bounded startup-banner detector independent.
use super::Mode;
use crate::engine::TerminalSideEvent;
use regex::{Regex, RegexSet};
use std::sync::LazyLock;

static BANNERS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"(?i)(?:^|\s)(?:>\s*)?OpenAI Codex(?:\s*\(|$|\s)",
        r"(?i)(?-u:\b)Welcome to Claude Code(?-u:\b)|✳",
        r"(?i)GitHub Copilot",
        r"(?i)(?:^|[\r\n\u2028\u2029])[ \t│]*(?:Welcome to the Antigravity CLI(?-u:\b)|Antigravity CLI[ \t]+v?[0-9]+\.[0-9]+\.[0-9]+[ \t]*[\r\n│|·])",
        r"(?i)Gemini CLI",
        r"(?i)Factory Droid|Factory\.ai",
        r"(?i)(?-u:\b)(?:Moonshot|Kimi)(?-u:\b)",
        r"(?i)(?-u:\b)Welcome to Qoder CLI(?-u:\b)",
    ]).unwrap()
});
const IDS: [&str; 8] = [
    "codex", "claude", "copilot", "agy", "gemini", "droid", "kimi", "qoder",
];
// Expanding a 512-character Unicode wildcard into the shared regex set
// costs ~830 KiB even for sessions that never print a block character.
fn banner(text: &str) -> Option<&'static str> {
    let matched = BANNERS.matches(text).iter().next();
    // Preserve the original ordering between Droid and Kimi.
    if matched.is_none_or(|index| index >= 6) && opencode_banner(text) {
        return Some("opencode");
    }
    matched.map(|index| IDS[index])
}

fn opencode_banner(text: &str) -> bool {
    // Match the two TUI rows separately. The installer uses shaded blocks,
    // and the whitespace between glyphs can change with terminal width.
    if !text.contains("█▀▀█") {
        return false;
    }
    static TOP: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"█▀▀█\s+█▀▀█\s+█▀▀█\s+█▀▀▄").unwrap());
    static BOTTOM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"█  █\s+█  █\s+█▀▀▀\s+█  █").unwrap());
    let mut bottoms = BOTTOM.find_iter(text).peekable();
    for top in TOP.find_iter(text) {
        while bottoms.peek().is_some_and(|row| row.start() < top.end()) {
            bottoms.next();
        }
        let Some(bottom) = bottoms.peek() else { break };
        // Electron's non-Unicode regex limits the gap to 512 UTF-16 units.
        if text[top.end()..bottom.start()]
            .encode_utf16()
            .take(513)
            .count()
            <= 512
        {
            return true;
        }
    }
    false
}

static MENU: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:Opt|\[Host\])>(?:\s+\S.*)?$").unwrap());
static HOST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:\[[A-Fa-f0-9:.]+\]|[A-Za-z0-9_][A-Za-z0-9_.-]*)$").unwrap());
static PROMPTS: LazyLock<Vec<(Regex, usize)>> = LazyLock::new(|| {
    [
    (r"^(?:\([^()\r\n]+\)\s+)?\[([^\s@\]]+)@([^\s\]:#$%]+)(?:\s+[^\]\r\n]+)?\](?:[$#%]|\s+[A-Za-z][A-Za-z0-9_.-]{0,31}\s*=\s*(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d))?$",2),
    (r"^#\s+([^\s@]+)\s+@\s+([^\s\]]+)",2),
    (r"^(?:\([^()\r\n]+\)\s+)?([^\s@():\]]+)@([^\s\]:#$%]+)(?::[^\r\n#$%]*)?[$#%]?$",2),
    (r"^(?:\([^()\r\n]+\)\s+)?([^\s@]+)@([^\s:%#$]+)\s+[^\s%#$][^%#$\r\n]*\s+[#$%]$",2),
    (r"^([A-Za-z0-9_][A-Za-z0-9_.-]*):(?:~|/[^#$>\\\s]*)\s+[A-Za-z0-9_.-]+[#$]?$",1),
    (r"^([A-Za-z0-9_][A-Za-z0-9_.-]*):(?:~(?:/[^#$>\\\r\n]*)?|/[^#$>\\\r\n]*)[#$]?$",1),
].into_iter().map(|(pat,idx)|(Regex::new(pat).unwrap(),idx)).collect()
});

fn prompt_host(text: &str) -> Option<&str> {
    let mut lines = text.rsplit(['\r', '\n']).map(str::trim);
    let last = lines.next()?;
    if crate::compose_context::sensitive_challenge(last) {
        return None;
    }
    let marker = if last.is_empty() {
        lines.by_ref().find(|s| !s.is_empty())?
    } else {
        last
    };
    let identity = if matches!(marker, "$" | "#" | "%") {
        lines.find(|line| !line.is_empty() && *line != marker)?
    } else if !last.is_empty() && last.ends_with(['#', '$', '%']) {
        last
    } else {
        return None;
    };
    if crate::compose_context::sensitive_challenge(identity) {
        return None;
    }
    PROMPTS.iter().find_map(|(pat, index)| {
        let caps = pat.captures(identity)?;
        let host = caps.get(*index)?.as_str().trim_end_matches(['.', ',', ';']);
        HOST.is_match(host).then_some(host)
    })
}
fn append_tail(tail: &mut String, chunk: &str) {
    tail.push_str(chunk);
    if tail.len() <= 8192 {
        return;
    }
    let mut units = 0;
    let start = tail.char_indices().rev().find_map(|(i, c)| {
        units += c.len_utf16();
        (units > 8192).then_some(i + c.len_utf8())
    });
    if let Some(i) = start {
        tail.drain(..i);
    }
}

#[derive(Default)]
struct Visible(String);
impl vte::Perform for Visible {
    fn print(&mut self, c: char) {
        self.0.push(c);
    }
    fn execute(&mut self, b: u8) {
        if let b'\n' | b'\r' | b'\t' = b {
            self.0.push(b as char);
        }
    }
}
#[derive(Default)]
pub(crate) struct Signals {
    parser: vte::Parser,
    mode: Mode,
    ssh: bool,
    configured: bool,
    prompt_tail: String,
    jumped: bool,
    published: Option<(String, bool)>,
    startup_tail: String,
    scan_count: usize,
    known: bool,
}
impl Signals {
    pub(crate) fn configure(&mut self, mode: Mode, ssh: bool) {
        if (mode == Mode::Off) != (self.mode == Mode::Off) {
            self.startup_tail.clear();
            self.scan_count = 0;
        }
        self.mode = mode;
        self.ssh = ssh;
        self.configured = true;
    }
    pub(crate) fn enabled(&self) -> bool {
        self.mode != Mode::Off
    }
    pub(crate) fn set_known(&mut self, known: bool) {
        if self.known != known {
            self.known = known;
            self.scan_count = 0;
            self.startup_tail.clear();
        }
    }
    pub(crate) fn feed(&mut self, bytes: &[u8], events: &mut Vec<TerminalSideEvent>) {
        if !self.configured {
            return;
        }
        let scan = self.mode != Mode::Off && !self.known && self.scan_count < 16384;
        if !self.ssh && !scan {
            return;
        }
        let mut visible = Visible::default();
        self.parser.advance(&mut visible, bytes);
        if scan {
            self.scan_count += String::from_utf8_lossy(bytes).encode_utf16().count();
            append_tail(&mut self.startup_tail, &visible.0);
            if let Some(id) = banner(&self.startup_tail) {
                self.set_known(true);
                events.push(TerminalSideEvent::AgentBanner(id));
            }
        }
        if self.ssh {
            if !self.jumped && visible.0.contains('>') {
                let combined = format!("{}{}", self.prompt_tail, visible.0);
                self.jumped = combined
                    .split(['\n', '\r'])
                    .any(|line| MENU.is_match(line.trim()));
            }
            append_tail(&mut self.prompt_tail, &visible.0);
            if let Some(host) = prompt_host(&self.prompt_tail) {
                let state = (host.to_lowercase(), self.jumped);
                if self.published.as_ref() != Some(&state) {
                    self.published = Some(state);
                    events.push(TerminalSideEvent::PromptHost(
                        Some(host.to_owned()),
                        self.jumped,
                    ));
                }
            } else if self.published.is_some()
                && matches!(
                    self.prompt_tail.rsplit(['\n', '\r']).next().map(str::trim),
                    Some("Opt>" | "[Host]>")
                )
            {
                self.published = None;
                events.push(TerminalSideEvent::PromptHost(None, true));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::banner;

    #[test]
    fn block_banner_counts_utf16_units_and_keeps_provider_priority() {
        let top = "█▀▀█ █▀▀█ █▀▀█ █▀▀▄";
        let bottom = "█  █ █  █ █▀▀▀ █  █";
        let exact = format!("{top}\r\n{}{bottom}", "🟦".repeat(255));
        assert_eq!(banner(&exact), Some("opencode"));
        assert_eq!(banner(&format!("{top}x{}{bottom}", "🟦".repeat(256))), None);
        assert_eq!(banner(&format!("{top}{}{bottom}", "界".repeat(513))), None);
        assert_eq!(banner(&format!("Kimi {exact}")), Some("opencode"));
        assert_eq!(banner(&format!("{exact} Gemini CLI")), Some("gemini"));
        assert_eq!(
            banner(&format!("{top}{}{}", " ".repeat(513), exact)),
            Some("opencode")
        );
    }

    #[test]
    fn startup_banner_handles_redraws_localized_boundaries_and_split_colored_rows() {
        use super::{Mode, Signals, TerminalSideEvent};
        for (chunk, id) in [
            ("loading\r│ Antigravity CLI v2.4.0 │", "agy"),
            ("欢迎 Welcome to Claude Code！", "claude"),
            ("欢迎使用Kimi助手", "kimi"),
            ("提示：Welcome to Qoder CLI已就绪", "qoder"),
        ] {
            assert_eq!(banner(chunk), Some(id));
        }
        assert_eq!(banner("notKimi"), None);
        assert_eq!(banner("Welcome to Claude CodeX"), None);
        let mut signals = Signals::default();
        signals.configure(Mode::Agent, false);
        let mut events = Vec::new();
        signals.feed(
            "\x1b[90m█▀▀█   █▀▀█\t█▀▀█ █▀▀▄\x1b[0m\r\n".as_bytes(),
            &mut events,
        );
        signals.feed("█░░█ █░░█ █▀▀▀ █░░█\r\n".as_bytes(), &mut events);
        assert!(events.is_empty());
        signals.feed("\x1b[90m█  █\t█  █    █▀▀▀ ".as_bytes(), &mut events);
        signals.feed("█  █\x1b[0m".as_bytes(), &mut events);
        assert_eq!(events, [TerminalSideEvent::AgentBanner("opencode")]);
    }
}
