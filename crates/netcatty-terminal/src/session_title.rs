//! Connection names and transient terminal-reported titles have separate lifetimes.
pub(crate) mod output;
use gpui_kit::{App, Global};
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    Off,
    #[default]
    Agent,
    All,
}
impl Global for Mode {}
impl Mode {
    pub fn parse(value: &str) -> Self {
        match value {
            "off" => Self::Off,
            "all" => Self::All,
            _ => Self::Agent,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Agent => "agent",
            Self::All => "all",
        }
    }

    pub fn current(cx: &App) -> Self {
        cx.try_global::<Self>().copied().unwrap_or_default()
    }

    pub fn publish(self, cx: &mut App) {
        if cx.try_global::<Self>() != Some(&self) {
            cx.set_global(self);
        }
    }
}

const SPINNERS: &str = "⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏";
static ACTION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\[\s*[!.]\s*\]\s*(?:Action Required\s*)?").unwrap());
static AGY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:🚀 initializing|😴 idle|🤔 thinking|🏃 working|🛠️? tool_use)\s*\|").unwrap()
});
static AGY_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:antigravity(?: cli)?|agy)(?:$|\s*[·|:]\s|\s+[-–—]\s)").unwrap()
});
static SHELL_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:(?:[^@\s:]+@)?[^:\s]+:[ \t]*)?(?:~(?:/|$)|/|[A-Za-z]:[\\/])").unwrap()
});
static SHELL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:bash|zsh|fish|pwsh|powershell|sh|nu|xonsh|cmd)(?:\s|$|[(@])").unwrap()
});
static SHELL_HOST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[a-z0-9_.+\-]+@(\[[^\]\s]+\]|[a-z0-9][a-z0-9_.\-]*):\s*(.*)$").unwrap()
});

fn without_spinner(raw: &str) -> &str {
    raw.trim()
        .trim_start_matches(|c: char| {
            c.is_whitespace() || SPINNERS.contains(c) || "✳✴✶✻✽❋◆◇".contains(c)
        })
        .trim()
}
fn without_dots(raw: &str) -> &str {
    raw.trim_start_matches(|c: char| c.is_whitespace() || "·•….".contains(c))
        .trim()
}
fn phrase(title: &str, phrase: &str) -> bool {
    title.match_indices(phrase).any(|(i, _)| {
        !title[..i]
            .bytes()
            .next_back()
            .is_some_and(|b| b.is_ascii_alphanumeric())
            && !title[i + phrase.len()..]
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphanumeric())
    })
}
fn provider(raw: &str) -> Option<&'static str> {
    let lower = raw.to_lowercase();
    if AGY.is_match(raw) || (!SHELL_PATH.is_match(raw) && AGY_TITLE.is_match(raw)) {
        return Some("agy");
    }
    if raw.contains('✳') || phrase(&lower, "claude") {
        return Some("claude");
    }
    for (id, words) in [
        ("opencode", &["opencode"][..]),
        ("codex", &["codex", "chatgpt"]),
        ("copilot", &["copilot"]),
        ("codebuddy", &["codebuddy"]),
        ("qoder", &["qoder"]),
        ("gemini", &["gemini"]),
        ("kimi", &["moonshot", "kimi"]),
        ("droid", &["droid", "factory ai"]),
        ("cursor", &["cursor"]),
    ] {
        if words.iter().any(|word| phrase(&lower, word)) {
            return Some(id);
        }
    }
    (raw.chars().any(|c| SPINNERS.contains(c))
        && ["working", "thinking", "ready", "waiting"]
            .iter()
            .any(|w| phrase(&lower, w))
        && !phrase(&lower, "anthropic"))
    .then_some("codex")
}

fn shell_host(title: &str) -> Option<&str> {
    let caps = SHELL_HOST.captures(title)?;
    let host = caps.get(1)?.as_str();
    let suffix = caps.get(2)?.as_str();
    let path = suffix == "~" || suffix.starts_with("~/") || suffix.starts_with('/');
    let port = suffix.len() <= 5
        && suffix.bytes().all(|b| b.is_ascii_digit())
        && suffix.parse::<u16>().is_ok_and(|n| n != 0);
    if !path && !port {
        return None;
    }
    if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        ip.parse::<std::net::Ipv6Addr>().ok()?;
    }
    Some(host)
}

#[derive(Default)]
pub(crate) struct Presentation {
    pub(crate) provider: Option<&'static str>,
    pub(crate) dynamic: Option<String>,
    pub(crate) prompt_host: Option<String>,
    pub(crate) from_jump_server: bool,
}
impl Presentation {
    pub(crate) fn report_title(&mut self, raw: &str, mode: Mode) {
        let raw = raw.trim();
        let next = provider(raw);
        if mode == Mode::All || (mode == Mode::Agent && (self.provider.is_some() || next.is_some()))
        {
            let stored = without_dots(without_spinner(raw));
            self.dynamic = (!stored.is_empty()).then(|| stored.into());
        } else {
            self.dynamic = None;
        }
        if mode == Mode::Off {
            return;
        }
        if let Some(next) = next {
            self.provider = Some(next);
        } else if raw.is_empty() || SHELL.is_match(raw) || SHELL_PATH.is_match(raw) {
            self.provider = None;
        }
    }

    pub(crate) fn display<'a>(
        &'a self,
        mode: Mode,
        connection: &'a str,
        custom: Option<&'a str>,
    ) -> &'a str {
        if let Some(name) = custom.filter(|s| !s.is_empty()) {
            return name;
        }
        if mode == Mode::Off {
            return connection;
        }
        let dynamic = self.dynamic.as_deref().map(|stored| {
            let display = without_dots(ACTION.find(stored).map_or(stored, |m| &stored[m.end()..]));
            if display.is_empty() {
                stored
            } else {
                display
            }
        });
        if self.provider.is_some() {
            if let Some(title) = dynamic {
                return title;
            }
        }
        let host = self
            .prompt_host
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if mode != Mode::All {
            return host.filter(|_| self.from_jump_server).unwrap_or(connection);
        }
        let Some(title) = dynamic else {
            return host.unwrap_or(connection);
        };
        if let (Some(host), Some(reported)) = (host, shell_host(title)) {
            let key = |text: &str| {
                text.trim_start_matches('[')
                    .trim_end_matches(']')
                    .trim_end_matches('.')
                    .to_lowercase()
            };
            if key(host) != key(reported) {
                return host;
            }
        }
        title
    }
}

pub fn command_provider(command: &str) -> Option<&'static str> {
    let name = command
        .split_whitespace()
        .next()?
        .rsplit(['\\', '/'])
        .next()?
        .to_ascii_lowercase();
    let name = [".exe", ".cmd", ".bat", ".ps1"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
        .unwrap_or(&name);
    Some(match name {
        "claude" => "claude",
        "codex" => "codex",
        "opencode" => "opencode",
        "agy" => "agy",
        "gemini" => "gemini",
        "kimi" | "moonshot" => "kimi",
        "droid" | "factory" => "droid",
        "copilot" => "copilot",
        "cursor" => "cursor",
        "codebuddy" => "codebuddy",
        "grok" => "grok",
        "mimo" => "mimo",
        "qoder" | "qodercli" | "qodercn" | "qoderclicn" => "qoder",
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activity {
    Idle,
    Busy,
    Waiting,
}
impl Presentation {
    pub(crate) fn agent_icon(
        &self,
        mode: Mode,
        launch: Option<&'static str>,
    ) -> Option<(&'static str, Activity)> {
        let agent = self.provider.or(launch)?;
        let title = self.dynamic.as_deref().unwrap_or("");
        if mode == Mode::Off || title.is_empty() {
            return Some((agent, Activity::Idle));
        }
        let normalized = without_dots(without_spinner(title)).to_lowercase();
        let activity = if agent == "agy" && AGY.is_match(&normalized) {
            if normalized.starts_with("😴 idle") {
                Activity::Idle
            } else {
                Activity::Busy
            }
        } else if [
            "waiting",
            "permission",
            "approval",
            "confirm",
            "input required",
        ]
        .iter()
        .any(|word| phrase(&normalized, word))
        {
            Activity::Waiting
        } else if (agent == "agy"
            && ["tool_use", "initializing"]
                .iter()
                .any(|word| phrase(&normalized, word)))
            || title.chars().any(|c| SPINNERS.contains(c) || c == '✳')
            || ["working", "thinking", "running", "compacting", "generating"]
                .iter()
                .any(|word| phrase(&normalized, word))
        {
            Activity::Busy
        } else {
            Activity::Idle
        };
        Some((agent, activity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::TerminalSideEvent as E;
    #[test]
    fn ordinary_and_nested_prompts_and_coding_titles_stay_separate() {
        let mut s = Presentation::default();
        s.report_title("root@v2022:/var/log", Mode::Agent);
        assert_eq!(s.display(Mode::Agent, "Production", None), "Production");
        s.prompt_host = Some("target.example".into());
        s.from_jump_server = true;
        assert_eq!(s.display(Mode::Agent, "Production", None), "target.example");
        s.report_title("root@v2022:/var/log", Mode::All);
        assert_eq!(s.display(Mode::All, "Production", None), "target.example");
        for title in [
            "root@TARGET.EXAMPLE.: /tmp",
            "root@target.example:65535",
            "https://other.example",
            "SSH root@other:/cwd",
            "root@other:65536",
            "name@[broken]:1",
        ] {
            s.report_title(title, Mode::All);
            assert_eq!(s.display(Mode::All, "Production", None), title);
        }
        s.report_title("⠋ [!] Action Required · Codex waiting", Mode::Agent);
        assert_eq!(s.display(Mode::Agent, "Production", None), "Codex waiting");
        assert_eq!(
            s.agent_icon(Mode::Agent, None),
            Some(("codex", Activity::Waiting))
        );
        assert_eq!(s.display(Mode::All, "Production", Some("Deploy")), "Deploy");
        assert_eq!(s.display(Mode::Off, "Production", None), "Production");
        assert_eq!(
            command_provider("C:\\x\\QoderCliCN.exe hello"),
            Some("qoder")
        );
    }
    #[test]
    fn prompt_tail_and_startup_scanner_observe_only_original_visible_signals() {
        let mut scanner = output::Signals::default();
        scanner.configure(Mode::Agent, true);
        let mut out = Vec::new();
        for chunk in [
            b"\x1b]2;GitHub ".as_slice(),
            b"Copilot\x07\r\nOp",
            b"t> 1\r\n",
            b"[user@target ~]",
            b"$ ",
            b"\r\nOpt>",
        ] {
            scanner.feed(chunk, &mut out);
        }
        assert_eq!(
            out,
            vec![
                E::PromptHost(Some("target".into()), true),
                E::PromptHost(None, true)
            ]
        );
        scanner.feed(b"\r\n> OpenAI Co", &mut out);
        scanner.feed(b"dex (v1)", &mut out);
        assert_eq!(out.last(), Some(&E::AgentBanner("codex")));
        let mut scanner = output::Signals::default();
        scanner.configure(Mode::All, false);
        out.clear();
        scanner.feed(&vec![b'x'; 16384], &mut out);
        scanner.feed(b"\r\nWelcome to Claude Code", &mut out);
        assert!(out.is_empty());
        scanner.configure(Mode::Off, false);
        scanner.configure(Mode::Agent, false);
        scanner.feed(b"Welcome to Claude Code", &mut out);
        assert_eq!(out, vec![E::AgentBanner("claude")]);
    }
}
