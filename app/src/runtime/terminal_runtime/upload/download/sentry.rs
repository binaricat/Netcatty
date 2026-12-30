use bytes::{Bytes, BytesMut};
use netcatty_transport::serial::crc16_xmodem;
use std::time::Duration;
use tokio::time::Instant;

const HEADER_PREFIX: &[u8] = b"**\x18B0";
const HEX_END: usize = 18;
const HEADER_LEN: usize = 20;
const PRINTABLE_WAIT: Duration = Duration::from_millis(16);
const HEADER_WAIT: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum RequestKind {
    Download,
    Upload,
}

enum Header {
    Invalid,
    Incomplete,
    Request(RequestKind),
}

fn request_header(wire: &[u8], detect_download: bool, detect_upload: bool) -> Header {
    let prefix_len = wire.len().min(HEADER_PREFIX.len());
    if wire[..prefix_len] != HEADER_PREFIX[..prefix_len] {
        return Header::Invalid;
    }
    if wire.len() <= HEADER_PREFIX.len() {
        return Header::Incomplete;
    }
    let kind = match wire[HEADER_PREFIX.len()] {
        b'0' if detect_download => RequestKind::Download,
        b'1' if detect_upload => RequestKind::Upload,
        _ => return Header::Invalid,
    };
    if !wire[4..wire.len().min(HEX_END)]
        .iter()
        .all(u8::is_ascii_hexdigit)
    {
        return Header::Invalid;
    }
    if wire.get(18).is_some_and(|&byte| byte != b'\r')
        || wire
            .get(19)
            .is_some_and(|&byte| byte != b'\n' && byte != 0x8a)
    {
        return Header::Invalid;
    }
    if wire.len() < HEADER_LEN {
        return Header::Incomplete;
    }

    let mut octets = [0; 7];
    for (target, digits) in octets.iter_mut().zip(wire[4..HEX_END].chunks_exact(2)) {
        // The header's ASCII digits have already been validated.
        let [high, low] =
            [digits[0], digits[1]].map(|digit| (digit as char).to_digit(16).unwrap() as u8);
        *target = high << 4 | low;
    }
    if crc16_xmodem(&octets[..5]).to_be_bytes() == octets[5..] {
        Header::Request(kind)
    } else {
        Header::Invalid
    }
}

pub(in crate::runtime::terminal_runtime) enum Input {
    Text(Bytes),
    Download { text: Bytes, wire: Bytes },
    Upload { text: Bytes, wire: Bytes },
}

#[derive(Default)]
pub(in crate::runtime::terminal_runtime) struct Sentry {
    fragment: Bytes,
    shown: usize,
    deadline: Option<Instant>,
}

impl Sentry {
    pub(in crate::runtime::terminal_runtime) fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub(in crate::runtime::terminal_runtime) fn expire(&mut self) -> Bytes {
        self.deadline = None;
        let visible = self.fragment.slice(self.shown..);
        if self.fragment.iter().all(|&byte| byte == b'*') {
            // Remember stars already displayed so a late ZDLE can still start a transfer.
            self.shown = self.fragment.len();
        } else {
            self.fragment = Bytes::new();
            self.shown = 0;
        }
        visible
    }

    #[cfg(test)]
    pub(in crate::runtime::terminal_runtime) fn feed(
        &mut self,
        bytes: Bytes,
        now: Instant,
    ) -> Input {
        self.feed_with(bytes, now, true, true)
    }

    pub(in crate::runtime::terminal_runtime) fn feed_with(
        &mut self,
        bytes: Bytes,
        now: Instant,
        detect_download: bool,
        detect_upload: bool,
    ) -> Input {
        let fragment = std::mem::take(&mut self.fragment);
        let shown = std::mem::take(&mut self.shown);
        self.deadline = None;
        let bytes = if fragment.is_empty() {
            bytes
        } else {
            let mut combined = BytesMut::with_capacity(fragment.len() + bytes.len());
            combined.extend_from_slice(&fragment);
            combined.extend_from_slice(&bytes);
            combined.freeze()
        };
        if !detect_download && !detect_upload {
            return Input::Text(bytes.slice(shown..));
        }

        for (start, _) in bytes.iter().enumerate().filter(|(_, byte)| **byte == b'*') {
            match request_header(&bytes[start..], detect_download, detect_upload) {
                Header::Invalid => continue,
                Header::Incomplete => {
                    let fragment = &bytes[start..];
                    let wait = if fragment.iter().all(|&byte| byte == b'*') {
                        PRINTABLE_WAIT
                    } else {
                        HEADER_WAIT
                    };
                    self.fragment = Bytes::copy_from_slice(fragment);
                    self.shown = shown.saturating_sub(start);
                    if self.shown < fragment.len() {
                        self.deadline = Some(now + wait);
                    }
                    return Input::Text(bytes.slice(shown.min(start)..start));
                }
                Header::Request(RequestKind::Download) => {
                    let mut next = start + HEADER_LEN;
                    if bytes.get(next) == Some(&0x11) {
                        next += 1;
                    }
                    return Input::Download {
                        text: bytes.slice(shown.min(start)..start),
                        wire: bytes.slice(next..),
                    };
                }
                Header::Request(RequestKind::Upload) => {
                    return Input::Upload {
                        text: bytes.slice(shown.min(start)..start),
                        wire: bytes.slice(start..),
                    };
                }
            }
        }
        Input::Text(bytes.slice(shown..))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REQUEST: &[u8] = b"**\x18B00000000000000\r\n\x11";

    fn make_hex_header(payload: [u8; 5], line_end: &[u8]) -> Vec<u8> {
        let crc = crc16_xmodem(&payload).to_be_bytes();
        let mut raw = [0u8; 7];
        raw[..5].copy_from_slice(&payload);
        raw[5..].copy_from_slice(&crc);
        let mut out = Vec::from(b"**\x18B".as_slice());
        for byte in raw {
            out.extend_from_slice(format!("{byte:02x}").as_bytes());
        }
        out.extend_from_slice(line_end);
        out
    }

    #[test]
    fn recognizes_a_valid_request_at_every_fragment_boundary() {
        for split in 0..HEADER_LEN {
            let now = Instant::now();
            let mut sentry = Sentry::default();
            let mut first = b"shell output ".to_vec();
            first.extend_from_slice(&REQUEST[..split]);
            let Input::Text(text) = sentry.feed(first.into(), now) else {
                panic!("partial header activated")
            };
            assert_eq!(text, &b"shell output "[..]);
            let mut second = REQUEST[split..].to_vec();
            second.extend_from_slice(b"remainder");
            let Input::Download { text, wire } = sentry.feed(second.into(), now) else {
                panic!("valid request missed at byte {split}")
            };
            assert!(text.is_empty());
            assert_eq!(wire, &b"remainder"[..]);
        }
    }

    #[test]
    fn recognizes_a_valid_zrinit_at_every_fragment_boundary_and_preserves_complete_header() {
        let zrinit = make_hex_header([1, 0, 0, 0, 0x23], b"\r\n\x11");
        for split in 0..HEADER_LEN {
            let now = Instant::now();
            let mut sentry = Sentry::default();
            let mut first = b"shell output ".to_vec();
            first.extend_from_slice(&zrinit[..split]);
            let Input::Text(text) = sentry.feed(first.into(), now) else {
                panic!("partial ZRINIT activated at split {split}")
            };
            assert_eq!(text, &b"shell output "[..]);
            let mut second = zrinit[split..].to_vec();
            second.extend_from_slice(b"remainder");
            let Input::Upload { text, wire } = sentry.feed(second.into(), now) else {
                panic!("valid ZRINIT missed at byte {split}")
            };
            assert!(text.is_empty());
            assert_eq!(wire, [zrinit.as_slice(), b"remainder"].concat());
        }
    }

    #[test]
    fn recognizes_zrinit_with_high_bit_lf_and_strips_prefix_after_preceding_star() {
        let zrinit = make_hex_header([1, 0x00, 0x04, 0, 0x63], b"\r\x8a");
        let mut sentry = Sentry::default();
        let mut input = b"***".to_vec();
        input.extend_from_slice(&zrinit[2..]);
        let Input::Upload { text, wire } = sentry.feed(input.into(), Instant::now()) else {
            panic!("expected upload trigger after leading star")
        };
        assert_eq!(text, &b"*"[..]);
        assert_eq!(wire, zrinit);
    }

    #[test]
    fn shows_normal_stars_promptly_without_losing_late_request_context() {
        let now = Instant::now();
        let mut sentry = Sentry::default();
        let Input::Text(text) = sentry.feed(Bytes::from_static(b"**"), now) else {
            panic!()
        };
        assert!(text.is_empty());
        assert_eq!(sentry.deadline(), Some(now + PRINTABLE_WAIT));
        assert_eq!(sentry.expire(), &b"**"[..]);
        let Input::Download { text, wire } =
            sentry.feed(Bytes::from_static(&REQUEST[2..]), now + PRINTABLE_WAIT)
        else {
            panic!()
        };
        assert!(text.is_empty() && wire.is_empty());
    }

    #[test]
    fn shows_normal_stars_promptly_without_losing_late_zrinit_context() {
        let zrinit = make_hex_header([1, 0, 0, 0, 0x23], b"\r\n");
        let now = Instant::now();
        let mut sentry = Sentry::default();
        let Input::Text(text) = sentry.feed(Bytes::from_static(b"prompt **"), now) else {
            panic!()
        };
        assert_eq!(text, &b"prompt "[..]);
        assert_eq!(sentry.deadline(), Some(now + PRINTABLE_WAIT));
        assert_eq!(sentry.expire(), &b"**"[..]);
        let Input::Upload { text, wire } = sentry.feed(
            Bytes::copy_from_slice(&zrinit[2..]),
            now + PRINTABLE_WAIT,
        ) else {
            panic!("expected late ZRINIT upload trigger")
        };
        assert!(text.is_empty());
        assert_eq!(wire, zrinit);
    }

    #[test]
    fn returns_invalid_crc_and_expired_binary_prefix_as_normal_output() {
        let now = Instant::now();
        let mut sentry = Sentry::default();
        let bad_crc = Bytes::from_static(b"**\x18B00000000000001\r\n");
        let Input::Text(text) = sentry.feed(bad_crc.clone(), now) else {
            panic!()
        };
        assert_eq!(text, bad_crc);
        let mut bad_zrinit_crc = make_hex_header([1, 0, 0, 0, 0x23], b"\r\n");
        let crc_idx = 14;
        bad_zrinit_crc[crc_idx] = if bad_zrinit_crc[crc_idx] == b'0' { b'1' } else { b'0' };
        let bad_zrinit = Bytes::from(bad_zrinit_crc);
        let Input::Text(text) = sentry.feed(bad_zrinit.clone(), now) else {
            panic!("invalid ZRINIT CRC must pass through as text")
        };
        assert_eq!(text, bad_zrinit);

        let Input::Text(text) = sentry.feed(Bytes::from_static(b"**\x18B0"), now) else {
            panic!()
        };
        assert!(text.is_empty());
        assert_eq!(sentry.deadline(), Some(now + HEADER_WAIT));
        assert_eq!(sentry.expire(), &b"**\x18B0"[..]);
        assert_eq!(sentry.deadline(), None);

        let Input::Text(text) = sentry.feed(Bytes::from_static(b"**\x18B01"), now + HEADER_WAIT)
        else {
            panic!()
        };
        assert!(text.is_empty());
        assert_eq!(sentry.deadline(), Some(now + HEADER_WAIT * 2));
        assert_eq!(sentry.expire(), &b"**\x18B01"[..]);
        assert_eq!(sentry.deadline(), None);
    }
}
