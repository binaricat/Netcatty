use std::sync::LazyLock;

pub(crate) fn units(text: &str) -> u64 {
    text.encode_utf16().count() as u64
}

/// Accumulate all rows before rounding, as in the Electron estimator.
/// Character limits elsewhere continue to use UTF-16 units.
#[derive(Default)]
pub(crate) struct Counts {
    other: u64,
    cjk: u64,
    pub(super) vision: u64,
}

impl Counts {
    pub(crate) fn add(&mut self, text: &str) {
        static CJK: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(r"[\p{sc=Han}\p{sc=Hiragana}\p{sc=Katakana}\p{sc=Hangul}]").unwrap()
        });
        if text.is_ascii() {
            self.other += text.len() as u64;
            return;
        }
        self.other += units(text);
        for m in CJK.find_iter(text) {
            self.other -= if m.len() == 4 { 2 } else { 1 };
            self.cjk += 1;
        }
    }

    pub(crate) fn estimate(&self, provider: &str) -> u64 {
        tokens(self.other, provider) + (self.cjk * 3).div_ceil(4) + self.vision
    }
}

pub(crate) fn estimate_text(text: &str, provider: &str) -> u64 {
    let mut counts = Counts::default();
    counts.add(text);
    counts.estimate(provider)
}

fn tokens(chars: u64, provider: &str) -> u64 {
    let provider = provider.to_ascii_lowercase();
    let divisor = if provider.contains("openai") || provider.contains("gpt") {
        35
    } else if provider.contains("anthropic") || provider.contains("claude") {
        32
    } else if provider.contains("google") || provider.contains("gemini") {
        38
    } else {
        40
    };
    chars.saturating_mul(10).div_ceil(divisor)
}

pub(crate) fn boundary(units: &[u16], offset: usize) -> usize {
    let offset = offset.min(units.len());
    if matches!(units.get(offset), Some(0xdc00..=0xdfff)) {
        offset - 1
    } else {
        offset
    }
}

pub(crate) fn text(units: &[u16]) -> String {
    String::from_utf16(units).expect("whole UTF-16 characters")
}

pub(crate) fn edges(source: &str, head: usize, tail: usize, marker: &str) -> String {
    join_edges(source, head, tail, marker, true)
}

fn join_edges(source: &str, head: usize, tail: usize, marker: &str, trim: bool) -> String {
    let units: Vec<_> = source.encode_utf16().collect();
    let end = boundary(&units, head);
    let mut start = units.len().saturating_sub(tail);
    if start != boundary(&units, start) {
        start += 1;
    }
    let (left, right) = (text(&units[..end]), text(&units[start..]));
    if trim {
        format!("{}{marker}{}", left.trim_end(), right.trim_start())
    } else {
        format!("{left}{marker}{right}")
    }
}

pub(crate) fn truncate(text: &str, limit: usize) -> String {
    if text.encode_utf16().count() <= limit {
        return text.to_owned();
    }
    let marker = "\n\n[... output truncated for request size ...]\n\n";
    let budget = limit - marker.len();
    let head = if budget > 4800 { budget / 5 } else { 800 };
    edges(text, head, budget - head, marker)
}

pub(crate) fn compress(text: &str) -> String {
    static ANSI: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"[\x1b\u009b][\[\]()#;?]*(?:(?:[a-zA-Z\d]*(?:;[-a-zA-Z\d/#&.:=?%@~_]+)*)?\x07|(?:\d{1,4}(?:[;:]\d{0,4})*)?[\dA-PR-TZcf-nq-uy=><~])").unwrap()
    });
    static PAYLOAD: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?:[A-Za-z0-9+/]{4}){125,}={0,2}").unwrap());
    let value = ANSI.replace_all(text, "").replace("\r\n", "\n");
    let mut lines = Vec::new();
    let mut repeat = 0;
    for line in value.split('\n') {
        let mut line = line.rsplit('\r').next().unwrap_or_default().to_owned();
        line.retain(|c| c == '\t' || (c >= ' ' && c != '\x7f'));
        let mut line = PAYLOAD
            .replace_all(&line, |m: &regex::Captures| {
                format!("[base64-like payload omitted: {} chars]", m[0].len())
            })
            .into_owned();
        let len = line.encode_utf16().count();
        if len > 2000 {
            line = join_edges(
                &line,
                960,
                960,
                &format!("[... long line shortened: {len} chars ...]"),
                false,
            );
        }
        if lines.last() == Some(&line) {
            repeat += 1;
            if repeat > 2 {
                continue;
            }
        } else {
            repeat = 0;
        }
        lines.push(line);
    }
    lines.join("\n")
}
