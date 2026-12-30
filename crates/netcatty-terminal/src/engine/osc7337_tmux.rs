//! Recognize OSC 7337 with one or two exact tmux passthrough envelopes.
//! Never feed an unescaped passthrough body back to a VT or image parser.
use super::*;

const DCS: &[u8] = b"\x1bPtmux;";
// The scanner consumes the outer DCS and ST. In a second wrapper,
// ESC bytes of both the inner DCS and its already escaped OSC double.
const SINGLE_START: &[u8] = b"\x1b\x1b]7337;";
const SINGLE_END: &[u8] = b"\x07";
const DOUBLE_START: &[u8] = b"\x1b\x1bPtmux;\x1b\x1b\x1b\x1b]7337;";
const DOUBLE_END: &[u8] = b"\x07\x1b\x1b\\";
const MAX_PAYLOAD: usize = 4096;
const LIMIT: usize = DOUBLE_START.len() + MAX_PAYLOAD + DOUBLE_END.len();

#[derive(Default)]
pub(super) struct Scanner {
    prefix: usize,
    string: Option<u8>,
    nested: bool,
    escaped: bool,
    rejected: bool,
    body: Vec<u8>,
}

impl Scanner {
    // Pass through the harmless DCS introducer as it arrives, so split
    // non-tmux control strings remain completely unchanged.
    fn marker(&mut self, byte: u8) -> bool {
        if self.prefix == 1 {
            match byte {
                b'P' | b'_' | b']' | b'X' | b'^' => {
                    self.nested = self.string.is_some();
                    self.string = Some(byte);
                }
                b'\\' => self.string = None,
                _ => {}
            }
        }
        if matches!(byte, 0x18 | 0x1a) || (byte == 7 && self.string == Some(b']')) {
            self.string = None;
        }
        self.prefix = if byte == DCS[self.prefix] {
            self.prefix + 1
        } else {
            usize::from(byte == 27)
        };
        self.prefix == DCS.len()
    }

    fn payload(&self) -> Option<&str> {
        if self.rejected || self.nested {
            return None;
        }
        let data = if let Some(body) = self.body.strip_prefix(SINGLE_START) {
            body.strip_suffix(SINGLE_END)?
        } else {
            self.body
                .strip_prefix(DOUBLE_START)?
                .strip_suffix(DOUBLE_END)?
        };
        if data.len() > MAX_PAYLOAD {
            return None;
        }
        let payload = std::str::from_utf8(data).ok()?;
        (payload.starts_with("open-editor;") && !payload.contains(char::is_control))
            .then_some(payload)
    }
}

impl TerminalEngine {
    pub(super) fn feed_source_chunks(&self, bytes: &[u8], boundaries: &[usize]) {
        let mut scan = self.tmux.lock();
        if scan.prefix == 0 && scan.string.is_none() && !bytes.contains(&27) {
            return self.feed_unwrapped(bytes, boundaries);
        }
        let mut start = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            if scan.prefix < DCS.len() {
                if scan.marker(byte) {
                    self.feed_unwrapped(&bytes[start..=index], &[]);
                }
                continue;
            }
            // Only an unpaired ESC followed by backslash closes the wrapper.
            // Double ESC must remain opaque, even in a rejected/oversized frame.
            if scan.escaped && byte == b'\\' {
                scan.body.pop();
                self.feed_unwrapped(b"\x1b\\", &[]);
                if let Some(payload) = scan.payload() {
                    let inner = self.inner.lock();
                    if !inner.interrupt_gate.is_armed() {
                        inner
                            .event_proxy
                            .push(TerminalSideEvent::Osc7337ExternalEditor {
                                payload: payload.to_owned(),
                            });
                    }
                }
                *scan = Scanner::default();
                start = index + 1;
            } else if matches!(byte, 0x18 | 0x1a) {
                self.feed_unwrapped(&[byte], &[]);
                *scan = Scanner::default();
                start = index + 1;
            } else {
                scan.escaped = !scan.escaped && byte == 27;
                if scan.body.len() <= LIMIT {
                    scan.body.push(byte);
                } else {
                    scan.rejected = true;
                }
            }
        }
        if scan.prefix < DCS.len() && start < bytes.len() {
            self.feed_unwrapped(&bytes[start..], if start == 0 { boundaries } else { &[] });
        }
    }
}
