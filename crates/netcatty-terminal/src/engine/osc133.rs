//! OSC 133 input boundaries for the idle-shell gate. This never emits input.
//! Read actual OSC dispatches from the existing VTE observer. A right prompt
//! is only decoration if its complete cursor round trip fits the live grid.
use super::*;
use crate::prompt_security::is_sensitive_terminal_challenge;
use std::sync::LazyLock;
use unicode_width::UnicodeWidthChar;

#[derive(Clone, Copy)]
enum Marker {
    Start,
    Input,
    Secondary,
    Busy,
}

#[derive(Default)]
pub(super) struct Tracker {
    marker: Option<Marker>,
    pending_st: Option<Marker>,
    active: bool,
    busy: bool,
    blocked: bool,
    printed: bool,
    boundary: Option<Box<Boundary>>,
}

struct Boundary {
    point: Point,
    prompt: String,
    paint: Vec<u8>,
    painted: bool,
    edited: bool,
    continued: bool,
    erased: usize,
}

impl Tracker {
    pub(super) fn osc(&mut self, params: &[&[u8]], bell: bool) {
        self.pending_st = None;
        let [b"133", op, rest @ ..] = params else {
            return;
        };
        let marker = match *op {
            b"A" if rest.contains(&b"k=s".as_slice()) || params.len() >= 16 => Marker::Secondary,
            b"A" => Marker::Start,
            b"B" => Marker::Input,
            b"C" | b"D" => Marker::Busy,
            _ => return,
        };
        if bell {
            self.marker = Some(marker)
        } else {
            self.pending_st = Some(marker)
        }
    }

    // VTE notifies osc_dispatch at ESC, before ST is complete. Only
    // a backslash directly following that ESC may finish the marker.
    pub(super) fn interrupt_st(&mut self) {
        if self.pending_st.take().is_some() {
            self.blocked = true;
        }
    }

    pub(super) fn escape(&mut self, byte: u8) {
        if let Some(m) = self.pending_st.take() {
            if byte == b'\\' {
                self.marker = Some(m);
            } else {
                self.blocked = true;
            }
        }
    }

    pub(super) fn print(&mut self) {
        self.interrupt_st();
        self.printed = true;
    }

    // core_engine splits after every BEL and backslash, so the grid here
    // reflects the cursor at the marker, never later text in the same write.
    pub(super) fn observe(&mut self, bytes: &[u8], term: &Term<TermEventProxy>, syncing: bool) {
        let grid = term.grid();
        let point = grid.cursor.point;
        match self.marker.take() {
            Some(m @ (Marker::Busy | Marker::Secondary)) => {
                let secondary = matches!(m, Marker::Secondary);
                self.busy = true;
                self.active = true;
                self.blocked = secondary;
                self.boundary = None;
                self.printed = false;
            }
            Some(Marker::Start) => {
                self.busy = false;
                if let Some(old) = self.boundary.take() {
                    self.blocked |= old.edited || old.continued || self.printed;
                }
                self.active = true;
                self.printed = false;
                self.blocked |= syncing || term.mode().contains(TermMode::ALT_SCREEN);
            }
            Some(Marker::Input) => {
                if !self.active
                    || self.busy
                    || self.blocked
                    || !self.printed
                    || self.boundary.is_some()
                    || syncing
                    || term.mode().contains(TermMode::ALT_SCREEN)
                {
                    self.blocked = true;
                    return;
                }
                let prompt = extract_text_row(grid, point.line.0, true);
                if prompt.trim().is_empty()
                    || is_sensitive_terminal_challenge(&prompt)
                    || grid.cursor.input_needs_wrap
                    || super::selection_text::written_columns(&grid[point.line][..])
                        > point.column.0
                {
                    self.blocked = true;
                    return;
                }
                self.boundary = Some(Box::new(Boundary {
                    point,
                    prompt,
                    paint: Vec::new(),
                    painted: false,
                    edited: false,
                    continued: false,
                    erased: 0,
                }));
                self.printed = false;
            }
            None => {
                let Some(b) = self.boundary.as_mut() else {
                    return;
                };
                b.continued |= bytes.contains(&b'\n');
                if b.continued {
                    b.paint.clear();
                    return;
                }
                if b.edited
                    || b.painted
                    || bytes.contains(&b'\r')
                    || (b.paint.is_empty() && !bytes.starts_with(b"\x1b"))
                    || b.paint.len().saturating_add(bytes.len()) > 4096
                {
                    b.edited = true;
                    b.painted = false;
                    b.paint.clear();
                    // A full redraw after an explicit erase can restore an
                    // empty prompt. Never infer deletion from BS-space-BS.
                    const CLEAR: &[u8] = b"\r\x1b[2K";
                    for &byte in bytes {
                        let expected = if b.erased < CLEAR.len() {
                            CLEAR.get(b.erased)
                        } else {
                            b.prompt.as_bytes().get(b.erased - CLEAR.len())
                        };
                        b.erased = if expected == Some(&byte) {
                            b.erased + 1
                        } else {
                            usize::from(byte == b'\r')
                        };
                    }
                    if b.erased == CLEAR.len() + b.prompt.len()
                        && point == b.point
                        && extract_text_row(grid, point.line.0, true) == b.prompt
                    {
                        b.edited = false;
                        b.erased = 0;
                        self.printed = false;
                    }
                    return;
                }
                b.paint.extend_from_slice(bytes);
                if bytes.ends_with(b"h") && valid_paint(&b.paint, b.point.column.0, grid.columns())
                {
                    b.painted = true;
                    b.paint.clear();
                    self.printed = false;
                }
            }
        }
    }

    // None retains the pre-existing prompt recognizer, including A-only integrations.
    pub(super) fn idle(&self, term: &Term<TermEventProxy>) -> Option<bool> {
        if self.busy || self.blocked || self.pending_st.is_some() {
            return Some(false);
        }
        if !self.active {
            return None;
        }
        let Some(b) = self.boundary.as_ref() else {
            // A-only integrations still need a conventional prompt. A
            // custom marker (for example λ) cannot qualify before B.
            let grid = term.grid();
            let line = extract_line_trimmed(grid, grid.cursor.point.line.0);
            return (!self.printed || !line.ends_with(['$', '#', '%', '>'])).then_some(false);
        };
        let grid = term.grid();
        if b.edited || b.continued || grid.cursor.point != b.point || grid.cursor.input_needs_wrap {
            return Some(false);
        }
        let line = extract_text_row(grid, b.point.line.0, true);
        Some(
            b.paint.is_empty()
                && if b.painted {
                    line.starts_with(&b.prompt)
                } else {
                    line == b.prompt
                },
        )
    }
}

fn valid_paint(bytes: &[u8], col: usize, cols: usize) -> bool {
    if !(bytes.ends_with(b"\x1b[?2004h") || bytes.ends_with(b"\x1b[?25h")) {
        return false;
    }
    static SGR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\x1b\[[0-9;:]*m").unwrap());
    static PAINT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"\A\x1b\[K\x1b\[([1-9][0-9]{0,3})C([^\x00-\x1f\x7f-\x9f]{1,256})\x1b\[([1-9][0-9]{0,3})D(?:\x1b\[\?1h\x1b=)?\x1b\[\?(?:2004|25)h\z").unwrap()
    });
    let Ok(data) = std::str::from_utf8(bytes) else {
        return false;
    };
    let plain = SGR.replace_all(data, "");
    let Some(c) = PAINT.captures(&plain) else {
        return false;
    };
    let advance = c[1].parse::<usize>().unwrap();
    let retreat = c[3].parse::<usize>().unwrap();
    !is_sensitive_terminal_challenge(&c[2])
        && col + retreat < cols
        && advance
            + c[2]
                .chars()
                .filter_map(UnicodeWidthChar::width)
                .sum::<usize>()
            == retreat
}

#[cfg(test)]
mod tests;
