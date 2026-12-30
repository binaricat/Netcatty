//! OSC 9 / 777 / 99 desktop notification parsing, multi-chunk assembly,
//! sanitization, and rate-limiting matching Electron `domain/terminalOscNotifications.ts`.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::{OscNotification, OscNotificationMode};

pub const DEFAULT_OSC_NOTIFICATION_TITLE: &str = "Netcatty";
pub const OSC_NOTIFICATION_TITLE_MAX: usize = 120;
pub const OSC_NOTIFICATION_BODY_MAX: usize = 500;

const OSC99_PENDING_TTL: Duration = Duration::from_secs(10);
const OSC99_PENDING_MAX: usize = 16;

const DEFAULT_LIMIT_WINDOW: Duration = Duration::from_secs(10);
const DEFAULT_LIMIT_MAX: usize = 4;
const DEFAULT_LIMIT_MIN_GAP: Duration = Duration::from_millis(400);

fn is_forbidden_osc_notification_char(ch: char) -> bool {
    let code = ch as u32;
    code <= 8 || code == 0x0b || code == 0x0c || (0x0e..=0x1f).contains(&code) || code == 0x7f
}

pub fn sanitize_osc_notification_text(value: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let filtered: String = value
        .chars()
        .filter(|&c| !is_forbidden_osc_notification_char(c))
        .collect();
    let collapsed = filtered.split_whitespace().collect::<Vec<_>>().join(" ");
    let count = collapsed.chars().count();
    if count <= max_chars {
        return collapsed;
    }
    let keep = max_chars.saturating_sub(1);
    let prefix: String = collapsed.chars().take(keep).collect();
    format!("{}…", prefix.trim_end())
}

pub fn resolve_osc_notification_presentation(
    notification: &OscNotification,
    fallback_title: &str,
) -> (String, String) {
    let fallback = {
        let s = sanitize_osc_notification_text(fallback_title, OSC_NOTIFICATION_TITLE_MAX);
        if s.is_empty() {
            DEFAULT_OSC_NOTIFICATION_TITLE.to_owned()
        } else {
            s
        }
    };
    let title = notification
        .title
        .as_deref()
        .map(|t| sanitize_osc_notification_text(t, OSC_NOTIFICATION_TITLE_MAX))
        .unwrap_or_default();
    let body = sanitize_osc_notification_text(&notification.body, OSC_NOTIFICATION_BODY_MAX);
    if !title.is_empty() && !body.is_empty() {
        (title, body)
    } else if !body.is_empty() {
        (fallback, body)
    } else if !title.is_empty() {
        (fallback, title)
    } else {
        (fallback, String::new())
    }
}

pub fn should_show_osc_desktop_notification(
    mode: OscNotificationMode,
    window_focused: bool,
    session_focused: bool,
) -> bool {
    match mode {
        OscNotificationMode::Off => false,
        OscNotificationMode::Unfocused => !window_focused || !session_focused,
        OscNotificationMode::Always => true,
    }
}

fn is_conemu_osc9_command(payload: &str) -> bool {
    let mut chars = payload.chars().peekable();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_digit() {
        return false;
    }
    while let Some(&c) = chars.peek() {
        if c.is_ascii_digit() {
            chars.next();
        } else {
            return c == ';';
        }
    }
    true
}

pub fn parse_osc9_payload(data: &str) -> Option<OscNotification> {
    let payload = data.trim();
    if payload.is_empty() || is_conemu_osc9_command(payload) {
        return None;
    }
    Some(OscNotification {
        title: None,
        body: payload.to_owned(),
    })
}

pub fn parse_osc777_payload(data: &str) -> Option<OscNotification> {
    let prefix = data.get(..7)?;
    if !prefix.eq_ignore_ascii_case("notify;") {
        return None;
    }
    let rest = &data[7..];
    match rest.split_once(';') {
        None => {
            let body = rest.trim();
            (!body.is_empty()).then(|| OscNotification {
                title: None,
                body: body.to_owned(),
            })
        }
        Some((t, b)) => {
            let title = t.trim();
            let body = b.trim();
            if title.is_empty() && body.is_empty() {
                None
            } else {
                Some(OscNotification {
                    title: (!title.is_empty()).then(|| title.to_owned()),
                    body: body.to_owned(),
                })
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Osc99Part {
    Title,
    Body,
}

struct Osc99Metadata {
    id: String,
    part: Osc99Part,
    done: bool,
    encoded: bool,
    close: bool,
}

fn parse_osc99_metadata(metadata: &str) -> Osc99Metadata {
    let mut fields = Osc99Metadata {
        id: String::new(),
        part: Osc99Part::Title,
        done: true,
        encoded: false,
        close: false,
    };
    if metadata.trim().is_empty() {
        return fields;
    }
    for token in metadata.split(':') {
        let Some((k, v)) = token.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let value = v.trim();
        if key.is_empty() {
            continue;
        }
        match key {
            "i" => fields.id = value.to_owned(),
            "p" if value == "title" => fields.part = Osc99Part::Title,
            "p" if value == "body" => fields.part = Osc99Part::Body,
            "d" => fields.done = value != "0",
            "e" => fields.encoded = value == "1",
            "p" | "a" if value == "close" => fields.close = true,
            _ => {}
        }
    }
    fields
}

fn decode_base64_utf8(input: &str) -> Option<String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut acc: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        if b.is_ascii_whitespace() {
            continue;
        }
        if b == b'=' {
            break;
        }
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(String::from_utf8_lossy(&out).into_owned())
}

fn decode_osc99_payload(payload: &str, encoded: bool) -> String {
    if !encoded {
        return payload.to_owned();
    }
    decode_base64_utf8(payload).unwrap_or_default()
}

struct Osc99Pending {
    title: String,
    body: String,
    updated_at: Instant,
}

#[derive(Default)]
pub struct Osc99Assembler {
    pending: HashMap<String, Osc99Pending>,
    order: VecDeque<String>,
}

impl Osc99Assembler {
    pub fn consume(&mut self, data: &str, now: Instant) -> Option<OscNotification> {
        self.prune(now);
        let (metadata, raw_payload) = match data.split_once(';') {
            Some((meta, payload)) => (meta, payload),
            None => ("", data),
        };
        let fields = parse_osc99_metadata(metadata);
        if fields.close {
            if !fields.id.is_empty() {
                self.remove_entry(&fields.id);
            }
            return None;
        }

        let payload = decode_osc99_payload(raw_payload, fields.encoded);
        let mut entry = self.take_entry(&fields.id).unwrap_or(Osc99Pending {
            title: String::new(),
            body: String::new(),
            updated_at: now,
        });
        match fields.part {
            Osc99Part::Body => entry.body.push_str(&payload),
            Osc99Part::Title => entry.title.push_str(&payload),
        }
        entry.updated_at = now;

        if !fields.done {
            self.insert_entry(fields.id, entry);
            return None;
        }

        if entry.title.trim().is_empty() && entry.body.trim().is_empty() {
            return None;
        }
        Some(OscNotification {
            title: (!entry.title.is_empty()).then_some(entry.title),
            body: entry.body,
        })
    }

    fn take_entry(&mut self, id: &str) -> Option<Osc99Pending> {
        let entry = self.pending.remove(id)?;
        if let Some(pos) = self.order.iter().position(|k| k == id) {
            self.order.remove(pos);
        }
        Some(entry)
    }

    fn remove_entry(&mut self, id: &str) {
        self.pending.remove(id);
        if let Some(pos) = self.order.iter().position(|k| k == id) {
            self.order.remove(pos);
        }
    }

    fn insert_entry(&mut self, id: String, entry: Osc99Pending) {
        self.pending.insert(id.clone(), entry);
        self.order.push_back(id);
        while self.pending.len() > OSC99_PENDING_MAX {
            if let Some(oldest) = self.order.pop_front() {
                self.pending.remove(&oldest);
            } else {
                break;
            }
        }
    }

    fn prune(&mut self, now: Instant) {
        let expired: Vec<String> = self
            .pending
            .iter()
            .filter_map(|(k, v)| {
                (now.saturating_duration_since(v.updated_at) > OSC99_PENDING_TTL).then(|| k.clone())
            })
            .collect();
        for key in expired {
            self.remove_entry(&key);
        }
    }
}

pub struct OscNotificationLimiter {
    window: Duration,
    max: usize,
    min_gap: Duration,
    stamps: HashMap<String, VecDeque<Instant>>,
}

impl Default for OscNotificationLimiter {
    fn default() -> Self {
        Self {
            window: DEFAULT_LIMIT_WINDOW,
            max: DEFAULT_LIMIT_MAX,
            min_gap: DEFAULT_LIMIT_MIN_GAP,
            stamps: HashMap::new(),
        }
    }
}

impl OscNotificationLimiter {
    pub fn allow(&mut self, key: &str, now: Instant) -> bool {
        let recent = self.stamps.entry(key.to_owned()).or_default();
        while recent
            .front()
            .is_some_and(|&stamp| now.saturating_duration_since(stamp) >= self.window)
        {
            recent.pop_front();
        }
        if let Some(&last) = recent.back() {
            if now.saturating_duration_since(last) < self.min_gap {
                return false;
            }
        }
        if recent.len() >= self.max {
            return false;
        }
        recent.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assembles_multi_chunk_and_encoded_osc99_notifications() {
        let mut assembler = Osc99Assembler::default();
        let t0 = Instant::now();
        assert!(assembler.consume("i=job1:p=title:d=0;Build ", t0).is_none());
        assert!(assembler.consume("i=job1:p=title:d=0;Status", t0).is_none());
        // e=1 base64("Passed!") == "UGFzc2VkIQ=="
        let done = assembler
            .consume("i=job1:p=body:d=1:e=1;UGFzc2VkIQ==", t0)
            .expect("final chunk emits notification");
        assert_eq!(done.title.as_deref(), Some("Build Status"));
        assert_eq!(done.body, "Passed!");
    }

    #[test]
    fn osc99_close_clears_pending_and_ttl_expires_stale_chunks() {
        let mut assembler = Osc99Assembler::default();
        let t0 = Instant::now();
        assert!(assembler.consume("i=c1:d=0;hello", t0).is_none());
        assert!(assembler.consume("i=c1:p=close;", t0).is_none());
        let after_close = assembler.consume("i=c1:d=1:p=body;world", t0).unwrap();
        assert_eq!(after_close.title, None);
        assert_eq!(after_close.body, "world");

        assert!(assembler.consume("i=stale:d=0;old ", t0).is_none());
        let later = t0 + Duration::from_secs(11);
        let fresh = assembler.consume("i=stale:d=1;new", later).unwrap();
        assert_eq!(fresh.title.as_deref(), Some("new"));
    }

    #[test]
    fn parses_osc9_and_osc777_and_filters_conemu_progress() {
        assert!(parse_osc9_payload("4;1;50").is_none());
        assert!(parse_osc9_payload("4").is_none());
        assert_eq!(parse_osc9_payload("Done").unwrap().body, "Done");
        let n = parse_osc777_payload("NOTIFY;Title;Body").unwrap();
        assert_eq!(n.title.as_deref(), Some("Title"));
        assert_eq!(n.body, "Body");
    }

    #[test]
    fn notification_limits_are_per_session_with_a_sliding_window() {
        let mut limiter = OscNotificationLimiter::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert!(limiter.allow("a", start));
        assert!(!limiter.allow("a", at(399)));
        assert!(limiter.allow("b", at(399)));
        for ms in [400, 800, 1200] {
            assert!(limiter.allow("a", at(ms)));
        }
        assert!(!limiter.allow("a", at(9999)));
        assert!(limiter.allow("a", at(10000)));
    }

    #[test]
    fn resolves_presentation_and_visibility_modes() {
        let note = OscNotification {
            title: Some("  ".into()),
            body: "line1\x07\nline2".into(),
        };
        let (title, body) = resolve_osc_notification_presentation(&note, "Server");
        assert_eq!(title, "Server");
        assert_eq!(body, "line1 line2");
        assert!(!should_show_osc_desktop_notification(OscNotificationMode::Off, false, false));
        assert!(!should_show_osc_desktop_notification(OscNotificationMode::Unfocused, true, true));
        assert!(should_show_osc_desktop_notification(OscNotificationMode::Unfocused, false, true));
        assert!(should_show_osc_desktop_notification(OscNotificationMode::Unfocused, true, false));
        assert!(should_show_osc_desktop_notification(OscNotificationMode::Always, true, true));
    }
}
