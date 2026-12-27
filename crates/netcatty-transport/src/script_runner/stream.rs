//! ANSI state belongs to one terminal connection. Control payloads are discarded
//! while streaming, even if OSC/DCS spans megabytes or ends in a later read.
#[derive(Default, Clone, Copy)]
enum Mode {
    #[default]
    Text,
    Escape,
    Csi,
    Intermediate,
    String {
        osc: bool,
        esc: bool,
    },
}

#[derive(Default)]
pub(super) struct TerminalStream {
    mode: Mode,
    pending: Vec<u8>,
}

impl TerminalStream {
    pub(super) fn push(&mut self, raw: &[u8]) -> String {
        use Mode::*;
        let mut visible = std::mem::take(&mut self.pending);
        visible.reserve(raw.len());
        for &byte in raw {
            self.mode = match (self.mode, byte) {
                (Text, 0x1b) => Escape,
                (Text, _) => {
                    visible.push(byte);
                    Text
                }
                (String { osc: true, .. }, 7) | (String { esc: true, .. }, b'\\') => Text,
                (String { osc, .. }, _) => String {
                    osc,
                    esc: byte == 0x1b,
                },
                (_, 0x1b) => Escape,
                (Escape, b'[') => Csi,
                (Escape, b']' | b'P' | b'^' | b'_' | b'X') => String {
                    osc: byte == b']',
                    esc: false,
                },
                (Escape | Intermediate, 0x20..=0x2f) => Intermediate,
                (Csi, 0x20..=0x3f) => Csi,
                _ => Text,
            };
        }
        match std::string::String::from_utf8(visible) {
            Ok(s) => s,
            Err(err) => {
                let mut bytes = err.into_bytes();
                // Keep at most one incomplete UTF-8 scalar. Invalid interior
                // sequences become replacement characters immediately.
                if let Some(last) = bytes.iter().rposition(|b| b & 0xc0 != 0x80) {
                    if bytes.len() - last < 4
                        && std::str::from_utf8(&bytes[last..])
                            .is_err_and(|e| e.error_len().is_none())
                    {
                        self.pending.extend_from_slice(&bytes[last..]);
                        bytes.truncate(last);
                    }
                }
                std::string::String::from_utf8_lossy(&bytes).into_owned()
            }
        }
    }
}
#[test]
fn terminal_stream_split_at_every_byte() {
    let bytes =
        "远程\x1b[31m🔑\x1b[0m\x1b]0;hidden $ \x1b\\\x1bPignored\x1b\\登录\x1b(B$ ".as_bytes();
    for size in 1..=bytes.len() {
        let mut stream = TerminalStream::default();
        let text: String = bytes.chunks(size).map(|chunk| stream.push(chunk)).collect();
        assert_eq!(text, "远程🔑登录$ ", "chunk size {size}");
    }
}
