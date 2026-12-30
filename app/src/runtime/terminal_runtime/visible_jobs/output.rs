use super::*;
use netcatty_transport::ai::secret_redaction::REDACTED;
use std::sync::LazyLock;

const WINDOW: u64 = 256 * 1024;
const MAX_PENDING: usize = WINDOW as usize * 4;
static UNSAFE_FRAGMENT: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?ix)
        \b (?: sk- | gh[pousr]_ ) [a-z0-9_-]+
        | \b Bearer \s* (?: [a-z0-9._~+/=-]{0,7} ) \s* $
    "#).unwrap()
});
static INCOMPLETE_ASSIGNMENT: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r#"(?ix)
        (?: (?: password | passwd | passphrase | pwd | token | secret | api[_-]?key | access[_-]?key | private[_-]?key | credential )
            [a-z0-9_.-]* ["']? \s* [=:] \s*
          | --(?: password | passwd | passphrase | pwd | token | secret | api-key | access-key | secret-key | private-key ) (?: \s+ | $ )
        ) ( "(?: \\. | [^"\\] )* \\? | '(?: \\. | [^'\\] )* \\? )? $
    "#).unwrap()
});

#[derive(Default)]
pub(super) struct Output {
    segments: VecDeque<Segment>,
    card: Option<VecDeque<u16>>,
    end: u64,
    pending: Vec<u8>,
    redactor: LineRedactor,
    withheld: Option<&'static str>,
}

#[derive(Default)]
struct LineRedactor {
    private_key: bool,
    continuation: bool,
    open_quote: Option<char>,
}

struct Segment {
    start: u64,
    units: u64,
    text: String,
    masked: bool,
}

// A legacy poll may start inside a quoted value from an earlier result of the same job.
#[derive(Default)]
pub(crate) struct PollReplay(HashMap<String, Option<(u64, LineRedactor)>>);

impl PollReplay {
    pub(crate) fn redact(&mut self, arguments: &Value, body: &str) -> Option<String> {
        let job = arguments["jobId"].as_str().filter(|id| !id.trim().is_empty())?;
        let offset = match arguments.get("offset") {
            Some(offset) => offset.as_u64()?,
            None => 0,
        };
        let mut value: Value = serde_json::from_str(body).ok()?;
        let output = value["output"].as_str()?;
        let next = value["nextOffset"].as_u64()?;
        // A missing prefix may contain the opening delimiter. Never resume at a guessed boundary.
        if value["jobId"] != job
            || value["outputBaseOffset"] != 0
            || value["outputTruncated"] != false
            || offset.checked_add(output.encode_utf16().count() as u64)? != next
            || (!output.is_empty() && !output.ends_with('\n') && value["done"] != true)
        {
            return None;
        }
        let state = self.0.entry(job.to_owned()).or_insert_with(|| Some(Default::default()));
        let (expected, redactor) = state.as_mut()?;
        if offset != *expected {
            return None;
        }
        *expected = next;
        let safe = output.split_inclusive('\n').map(|line| redactor.mask(line)).collect();
        if value["done"] == true {
            *state = None;
        }
        value["output"] = Value::String(safe);
        netcatty_domain::model_redaction::redact_value(&mut value);
        Some(value.to_string())
    }
}

impl LineRedactor {
    // The model redactor carries only the delimiter between polls.
    fn continue_quote(&mut self, line: &str) {
        let mut chars = line.chars();
        if self.open_quote.is_none() && self.continuation {
            chars = line.trim_start().chars();
            self.open_quote = chars.next().filter(|c| matches!(c, '\'' | '"'));
        }
        let Some(quote) = self.open_quote else { return };
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                chars.next();
            } else if ch == quote {
                self.open_quote = None;
                break;
            }
        }
    }

    fn mask(&mut self, line: &str) -> String {
        let private = self.private_key || line.contains("-----BEGIN ");
        self.private_key = private && !line.contains("-----END ");
        let text = redact_secrets_for_model(line, None);
        let assignment = INCOMPLETE_ASSIGNMENT.captures(line.trim_end());
        let fragment = UNSAFE_FRAGMENT.is_match(text.trim_end())
            || assignment.is_some()
            || (text != line && INCOMPLETE_ASSIGNMENT.is_match(text.trim_end()));
        let quoted = self.open_quote.is_some();
        self.continue_quote(line);
        if self.open_quote.is_none() {
            self.open_quote = assignment.and_then(|m| m.get(1)?.as_str().chars().next());
        }
        let mask = private || fragment || self.continuation || quoted;
        self.continuation = fragment || (self.continuation && line.trim().is_empty());
        if !mask {
            text
        } else if line.ends_with('\n') {
            format!("{REDACTED}\n")
        } else {
            REDACTED.into()
        }
    }
}

impl Output {
    pub(super) fn with_card() -> Self {
        Self { card: Some(VecDeque::new()), ..Self::default() }
    }

    pub(super) fn base(&self) -> u64 {
        self.end.saturating_sub(WINDOW)
    }

    pub(super) fn end(&self) -> u64 {
        self.end
    }

    pub(super) fn withhold(&mut self) {
        *self = Self {
            withheld: Some("Terminal input changed during execution; output withheld."),
            ..Self::default()
        };
    }

    pub(super) fn withheld(&self) -> Option<&'static str> {
        self.withheld
    }

    pub(super) fn feed(&mut self, bytes: &[u8]) {
        if self.withheld.is_some() {
            return;
        }
        for part in bytes.split_inclusive(|b| *b == b'\n') {
            if self.pending.len() + part.len() > MAX_PENDING {
                self.withhold();
                self.withheld = Some("Terminal line exceeded the capture limit; output withheld.");
                break;
            }
            self.pending.extend_from_slice(part);
            if part.ends_with(b"\n") {
                self.finish();
            }
        }
    }

    pub(super) fn finish(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        let line = netcatty_terminal::strip_ansi(&String::from_utf8_lossy(&self.pending))
            .replace("\r\n", "\n");
        self.pending.clear();
        let units = line.encode_utf16().count() as u64;
        if units == 0 {
            return;
        }
        let text = self.redactor.mask(&line);
        let masked = text != line;
        if let Some(last) = self
            .segments
            .back_mut()
            .filter(|s| !s.masked && !masked && s.units < 4096)
        {
            last.text.push_str(&text);
            last.units += units;
        } else {
            self.segments.push_back(Segment {
                start: self.end,
                units,
                text,
                masked,
            });
        }
        if let Some(card) = &mut self.card {
            let discard = (card.len() + units as usize).saturating_sub(WINDOW as usize);
            card.drain(..discard.min(card.len()));
            card.extend(line.encode_utf16().skip(units.saturating_sub(WINDOW) as usize));
        }
        self.end += units;
        while self
            .segments
            .front()
            .is_some_and(|s| s.start + s.units <= self.base())
        {
            self.segments.pop_front();
        }
    }

    pub(super) fn card_text(&self, start: u64, end: u64) -> Option<String> {
        if start < self.base() || end > self.end || start >= end {
            return None;
        }
        let range = (start - self.base()) as usize..(end - self.base()) as usize;
        let text = char::decode_utf16(self.card.as_ref()?.range(range).copied())
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect();
        Some(normalize_returns(text))
    }

    pub(super) fn read(&self, offset: u64) -> String {
        let offset = offset.max(self.base());
        let mut text = String::new();
        for s in &self.segments {
            if offset <= s.start {
                text.push_str(&s.text);
            } else if offset < s.start + s.units {
                if s.masked {
                    text.push_str(REDACTED);
                } else {
                    let units = s.text.encode_utf16().skip((offset - s.start) as usize);
                    text.extend(
                        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)),
                    );
                }
            }
        }
        normalize_returns(text)
    }
}

fn normalize_returns(text: String) -> String {
    if !text.contains('\r') {
        return text;
    }
    text.split_inclusive('\n')
        .map(|line| line.rsplit('\r').next().unwrap_or_default())
        .collect()
}
