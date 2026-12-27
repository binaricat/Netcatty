//! Incremental framing. Only intercept image introducers. Normal VT and
//! control strings continue to the existing parser with their bytes intact.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Protocol {
    Kitty,
    Iip(IipKind),
    ReportCellSize,
    Sixel { transparent: bool },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum IipKind {
    File,
    Start,
    Chunk,
    End,
}

#[derive(Default)]
pub(super) struct Scanner {
    prefix: Vec<u8>,
    kind: Option<Protocol>,
    bytes: Vec<u8>,
    escape: bool,
    rejected: bool,
}

pub(super) enum Part<'a> {
    Text(&'a [u8]),
    Discard(Protocol),
    Image(Protocol, &'a [u8]),
}

impl Scanner {
    pub fn feed(&mut self, input: &[u8], options: ImageOptions, mut emit: impl FnMut(Part<'_>)) {
        let mut at = 0;
        while at < input.len() {
            if self.kind.is_none() && self.prefix.is_empty() {
                let n = input[at..]
                    .iter()
                    .enumerate()
                    .position(|(i, &b)| {
                        b == 27 && matches!(input.get(at + i + 1), None | Some(b'_' | b']' | b'P'))
                    })
                    .unwrap_or(input.len() - at);
                if n > 0 {
                    emit(Part::Text(&input[at..at + n]));
                    at += n;
                }
                if at == input.len() {
                    break;
                }
            }
            let b = input[at];
            at += 1;
            if let Some(kind) = self.kind {
                if self.escape
                    || matches!(b, 24 | 26)
                    || (matches!(kind, Protocol::Iip(_) | Protocol::ReportCellSize) && b == 7)
                {
                    if !self.rejected && (self.escape && b == b'\\' || !self.escape && b == 7) {
                        emit(Part::Image(kind, &self.bytes));
                    } else {
                        emit(Part::Discard(kind));
                    }
                    let restart = self.escape && b != b'\\';
                    *self = Self::default();
                    if restart {
                        self.prefix.push(27);
                        at -= 1;
                    }
                } else if b == 27 {
                    self.escape = true;
                } else if !self.rejected {
                    if self.bytes.len() >= options.sequence_mb.clamp(1, 64) * 1024 * 1024 {
                        self.bytes = Vec::new();
                        self.rejected = true;
                    } else {
                        self.bytes.push(b);
                    }
                }
                continue;
            }
            self.prefix.push(b);
            let prefix = &self.prefix;
            const KITTY: &[u8] = b"\x1b_G";
            const REPORT: &[u8] = b"\x1b]1337;ReportCellSize";
            const IIP: &[(&[u8], IipKind)] = &[
                (b"\x1b]1337;File=", IipKind::File),
                (b"\x1b]1337;MultipartFile=", IipKind::Start),
                (b"\x1b]1337;FilePart=", IipKind::Chunk),
                (b"\x1b]1337;FileEnd", IipKind::End),
            ];
            let sixel = prefix
                .strip_prefix(b"\x1bP")
                .filter(|params| params.len() <= 48);
            let param = |v: &u8| v.is_ascii_digit() || *v == b';';
            let candidate = if prefix == KITTY {
                Some((Protocol::Kitty, options.kitty))
            } else if prefix == REPORT {
                Some((Protocol::ReportCellSize, options.iip))
            } else if let Some((_, kind)) = IIP.iter().find(|(key, _)| *key == prefix.as_slice()) {
                Some((Protocol::Iip(*kind), options.iip))
            } else if let Some(params) = sixel
                .and_then(|s| s.strip_suffix(b"q"))
                .filter(|s| s.iter().all(param))
            {
                let transparent = params.split(|&b| b == b';').nth(1).is_some_and(|v| {
                    v.strip_suffix(b"1")
                        .is_some_and(|pad| pad.iter().all(|&b| b == b'0'))
                });
                Some((Protocol::Sixel { transparent }, options.sixel))
            } else {
                None
            };
            if let Some((kind, allowed)) = candidate {
                self.kind = Some(kind);
                self.rejected = !allowed;
                self.prefix.clear();
            } else if !(KITTY.starts_with(prefix)
                || REPORT.starts_with(prefix)
                || IIP.iter().any(|(key, _)| key.starts_with(prefix))
                || sixel.is_some_and(|s| s.iter().all(param)))
            {
                if b == 27 {
                    self.prefix.pop();
                    emit(Part::Text(&self.prefix));
                    self.prefix.clear();
                    self.prefix.push(27);
                } else {
                    emit(Part::Text(prefix));
                    self.prefix.clear();
                }
            }
        }
    }
}
