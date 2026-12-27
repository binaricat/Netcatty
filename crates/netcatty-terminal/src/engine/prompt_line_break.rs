//! Recognize the last shell prompt in a PTY write, without changing transport or recording bytes.
use super::{Term, TermEventProxy, TermMode, TerminalEngine};
use crate::autocomplete_prompt::{
    detect_prompt_from_lines, get_aligned_prompt_from_lines, is_non_prompt_line,
    reconcile_prompt_with_external_command,
};

#[derive(Default)]
pub(super) struct State {
    prompt: String,
    pending: bool,
    suppress_cache: bool,
}

impl TerminalEngine {
    /// Only hold a source write when it ends in a proper prefix of the pending prompt.
    /// Idle output, complete prompts, and inactive settings keep their ordinary latency.
    pub(super) fn partial_prompt(&self, data: &[u8]) -> Option<Vec<u8>> {
        let inner = self.inner.lock();
        let state = inner.prompt_line_break.as_ref()?;
        if !state.pending || state.prompt.len() < 2 || inner.term.mode().contains(TermMode::ALT_SCREEN) {
            return None;
        }
        let visible = visible_bytes(data);
        let prompt = state.prompt.as_bytes();
        if visible.ends_with(prompt) {
            return None;
        }
        let limit = visible.len().min(prompt.len() - 1);
        let matched = (1..=limit).rev().find(|&n| visible.ends_with(&prompt[..n]))?;
        Some(prompt[matched..].to_vec())
    }

    pub(super) fn set_force_prompt_new_line(&self, enabled: bool) {
        let mut inner = self.inner.lock();
        if inner.prompt_line_break.is_some() != enabled {
            inner.prompt_line_break = enabled.then(State::default);
        }
    }

    pub(super) fn note_prompt_submission(&self, command: &str) {
        let mut inner = self.inner.lock();
        if inner.term.mode().contains(TermMode::ALT_SCREEN) || self.is_sensitive_input() {
            return;
        }
        let super::EngineInner {
            term,
            prompt_line_break: Some(state),
            ..
        } = &mut *inner
        else {
            return;
        };
        let (lines, row, col) = Self::prompt_buffer_snapshot(term);
        let prompt = detect_prompt_from_lines(&lines, row, col, None);
        let command = if command.trim().is_empty() {
            prompt.user_input.trim()
        } else {
            command.trim()
        };
        if !command.is_empty() {
            let aligned = get_aligned_prompt_from_lines(&lines, row, col, command, true, None);
            let confirmed = if !aligned.prompt.is_at_prompt
                || is_non_prompt_line(&format!("{}{command}", aligned.prompt.prompt_text))
            {
                None
            } else if aligned.aligned_typed.as_deref() == Some(command) {
                Some(aligned.prompt)
            } else {
                reconcile_prompt_with_external_command(&aligned.prompt, command)
            };
            state.prompt = confirmed.map(|result| result.prompt_text).unwrap_or_default();
        }
        if prompt.is_at_prompt && prompt.user_input.is_empty() {
            state.prompt = prompt.prompt_text;
        }
        state.pending = true;
        state.suppress_cache = false;
    }
}

impl State {
    pub(super) fn observe(&mut self, term: &Term<TermEventProxy>) {
        if term.grid().cursor.point.column.0 == 0 {
            return;
        }
        let (lines, row, col) = TerminalEngine::prompt_buffer_snapshot(term);
        let prompt = detect_prompt_from_lines(&lines, row, col, None);
        if prompt.is_at_prompt && prompt.user_input.is_empty() {
            if !self.pending || !self.suppress_cache {
                self.prompt = prompt.prompt_text;
                self.pending = false;
            }
            self.suppress_cache = false;
        }
    }

    pub(super) fn prepare(
        &mut self,
        data: &[u8],
        cursor: usize,
        cols: usize,
        newline: bool,
    ) -> Option<Vec<u8>> {
        if !self.pending || self.prompt.is_empty() {
            return None;
        }
        // Retain the byte range before each visible byte. A prompt may start with SGR,
        // OSC hyperlinks, or a cursor move even if the first printed byte is ordinary text.
        let mut visible = Vec::with_capacity(data.len());
        let mut starts = vec![0; self.prompt.len().min(data.len())];
        let mut last_cr = None;
        let (mut index, mut start) = (0, 0);
        while index < data.len() {
            if data[index] == 27 {
                let (end, kind) = escape(data, index);
                if kind == Control::Cursor {
                    start = end;
                }
                index = end;
            } else {
                let slot = visible.len() % starts.len();
                starts[slot] = start;
                if data[index] == b'\r' {
                    last_cr = Some(index);
                }
                visible.push(data[index]);
                index += 1;
                start = index;
            }
        }
        let prefix = visible.strip_suffix(self.prompt.as_bytes());
        let reset = |byte: &u8| matches!(byte, b'\r' | b'\n');
        self.suppress_cache = (cursor > 0 && !visible.iter().any(reset))
            || prefix.is_some_and(|p| p.last().is_some_and(|b| !reset(b)));
        let prefix = prefix?;
        let distinct = self.prompt.trim();
        let length = distinct.encode_utf16().count();
        if !prefix.is_empty() && !(length >= 8 || length >= 6 && distinct.contains(['@', ':', '\\', '/'])) {
            return None;
        }
        let raw = starts[prefix.len() % starts.len()];
        let last_cr = last_cr.filter(|offset| *offset < raw);
        let measured = last_cr.map_or(&data[..raw], |cr| &data[cr + 1..raw]);
        let initial = if last_cr.is_some() { 0 } else { cursor };
        let column = measure_column(measured, initial, cols, newline);
        if column
            .is_some_and(|(col, separated)| col == 0 && (separated || prefix.last().is_some_and(reset)))
            || prefix.is_empty() && measured.is_empty() && cursor == 0
        {
            return None;
        }
        let mut output = Vec::with_capacity(data.len() + 2);
        output.extend_from_slice(&data[..raw]);
        output.extend_from_slice(b"\r\n");
        output.extend_from_slice(&data[raw..]);
        self.suppress_cache = false;
        Some(output)
    }
}

/// The terminal may insert SGR, OSC, or readline mode controls between prompt writes.
fn visible_bytes(data: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let Some(first) = data.iter().position(|&b| b == 27) else {
        return data.into();
    };
    let mut visible = data[..first].to_vec();
    let mut i = first;
    while i < data.len() {
        if data[i] == 27 {
            i = escape(data, i).0;
        } else {
            visible.push(data[i]);
            i += 1;
        }
    }
    visible.into()
}

pub(super) struct PromptFragment {
    pub(super) deadline: std::time::Instant,
    data: Vec<u8>,
    boundaries: Vec<usize>,
    remaining: Vec<u8>,
}

impl PromptFragment {
    pub(super) fn start(
        engine: &TerminalEngine,
        data: &[u8],
        received_at: std::time::Instant,
    ) -> Option<Self> {
        Some(Self {
            remaining: engine.partial_prompt(data)?,
            deadline: received_at + std::time::Duration::from_millis(16),
            data: data.to_vec(),
            boundaries: Vec::new(),
        })
    }

    /// A complete prompt in the new source write must retain its own boundary.
    pub(super) fn append(&mut self, data: &[u8], received_at: std::time::Instant) -> bool {
        if received_at > self.deadline {
            return false;
        }
        let visible = visible_bytes(data);
        let Some(rest) = self.remaining.strip_prefix(&*visible) else {
            return false;
        };
        let count = self.remaining.len() - rest.len();
        self.remaining.drain(..count);
        self.boundaries.push(self.data.len());
        self.data.extend_from_slice(data);
        true
    }

    pub(super) fn write(&self, engine: &TerminalEngine) {
        engine.feed_source_chunks(&self.data, &self.boundaries);
    }

    pub(super) fn complete(&self) -> bool {
        self.remaining.is_empty()
    }
}

#[derive(PartialEq, Eq)]
enum Control {
    Cursor,
    Other,
}

fn escape(data: &[u8], start: usize) -> (usize, Control) {
    match data.get(start + 1) {
        Some(b'[') => {
            let Some(end) = data[start + 2..]
                .iter()
                .position(|b| (0x40..=0x7e).contains(b))
                .map(|i| i + start + 2)
            else {
                return (data.len(), Control::Other);
            };
            let body = &data[start + 2..end];
            let mode = matches!(data[end], b'h' | b'l')
                && body.strip_prefix(b"?").is_some_and(|params| {
                    params
                        .split(|b| *b == b';')
                        .any(|p| matches!(number(p), 3 | 6 | 47 | 1047 | 1048 | 1049))
                });
            let cursor = b"@ABCDEFGHILMPSTXZ`adefrsu".contains(&data[end]) || mode;
            (end + 1, if cursor { Control::Cursor } else { Control::Other })
        }
        Some(b']' | b'P' | b'X' | b'^' | b'_') => {
            let mut index = start + 2;
            while index < data.len() {
                if data[index] == 7 {
                    return (index + 1, Control::Other);
                }
                if data[index..].starts_with(b"\x1b\\") {
                    return (index + 2, Control::Other);
                }
                index += 1;
            }
            (index, Control::Other)
        }
        Some(b'7' | b'8' | b'D' | b'E' | b'H' | b'M' | b'c') => (start + 2, Control::Cursor),
        Some(_) => (start + 2, Control::Other),
        None => (data.len(), Control::Other),
    }
}

fn number(part: &[u8]) -> usize {
    part.iter()
        .take_while(|b| b.is_ascii_digit())
        .fold(0usize, |n, b| {
            n.saturating_mul(10).saturating_add(usize::from(b - b'0'))
        })
}

/// The reference uses a conservative width estimate for ambiguous control sequences,
/// including customized tab stops, and restores certainty at an explicit cursor reset.
fn measure_column(data: &[u8], initial: usize, cols: usize, mut newline: bool) -> Option<(usize, bool)> {
    let cols = cols.max(1);
    let max = cols - 1;
    let mut col = Some(initial.min(max));
    let mut saved = None;
    let mut separated = false;
    let mut printable = false;
    let mut i = 0;
    let advance = |col: &mut Option<usize>, cells: usize, separated: &mut bool| {
        if let Some(c) = col {
            *separated |= cells >= cols - *c;
            *c = (*c + cells % cols) % cols;
        }
    };
    while i < data.len() {
        match data[i] {
            27 => {
                let (end, _) = escape(data, i);
                match *data.get(i + 1)? {
                    b'[' => {
                        let last = *data.get(end - 1)?;
                        if !(0x40..=0x7e).contains(&last) {
                            return None;
                        }
                        let body = &data[i + 2..end - 1];
                        let plain = body
                            .iter()
                            .all(|b| b.is_ascii_digit() || matches!(b, b';' | b':'));
                        let mut params = body.split(|b| *b == b';').map(number);
                        let count = params.next().unwrap_or(0).max(1);
                        match last {
                            b'C' | b'a' if plain => col = col.map(|c| c.saturating_add(count).min(max)),
                            b'D' if plain => col = col.map(|c| c.saturating_sub(count)),
                            b'G' | b'`' if plain => col = Some((count - 1).min(max)),
                            b'H' | b'f' if plain => {
                                col = Some(params.next().unwrap_or(0).saturating_sub(1).min(max));
                                separated = true;
                            }
                            b'E' | b'F' | b'r' if plain => {
                                col = Some(0);
                                separated = true;
                            }
                            b'A' | b'B' | b'd' | b'e' if plain => separated = true,
                            b'I' | b'Z' if plain => col = None,
                            b's' if body.is_empty() => saved = Some(col),
                            b'u' if body.is_empty() => col = saved?,
                            b'b' if plain && printable => advance(&mut col, count, &mut separated),
                            b'L' | b'M' if plain => col = Some(0),
                            b'h' | b'l' => {
                                if plain && body.split(|b| *b == b';').any(|p| number(p) == 20) {
                                    newline = last == b'h';
                                }
                            }
                            b'J' | b'K' | b'P' | b'S' | b'T' | b'X' | b'@' | b'c' | b'm' | b'n' | b'q' => {}
                            _ => col = None,
                        }
                    }
                    b'7' => saved = Some(col),
                    b'8' => col = saved?,
                    b'E' | b'c' => {
                        col = Some(0);
                        separated = true;
                    }
                    b']' | b'P' | b'X' | b'^' | b'_' | b'D' | b'M' | b'=' | b'>' | b'H' => {}
                    b'(' | b')' | b'*' | b'+' | b'-' | b'.' | b'/' if end < data.len() => {
                        i = end + 1;
                        continue;
                    }
                    _ => return None,
                }
                i = end;
                continue;
            }
            b'\n' | 11 | 12 => {
                separated = true;
                if newline {
                    col = Some(0);
                }
            }
            b'\r' => {
                separated = true;
                col = Some(0);
            }
            8 => col = col.map(|c| c.saturating_sub(1)),
            0 | 7 | 14 | 15 => {}
            32..=126 => {
                printable = true;
                advance(&mut col, 1, &mut separated);
            }
            b => {
                col = None;
                if b > 126 {
                    printable = false;
                }
            }
        }
        i += 1;
    }
    Some((col?, separated))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognized_prompt_uses_the_pty_chunk_boundary_and_keeps_its_styling() {
        let mut state = State {
            prompt: "$ ".into(),
            pending: true,
            ..Default::default()
        };
        assert_eq!(state.prepare(b"price $ ", 0, 80, false), None);
        assert!(state.suppress_cache);
        assert_eq!(
            state.prepare(b"\x1b[32m$ \x1b[0m", 8, 80, false).as_deref(),
            Some(b"\r\n\x1b[32m$ \x1b[0m".as_slice())
        );
        assert_eq!(state.prepare(b"\x1b[32m$ ", 0, 80, false), None);
        state.prompt = "demo@box:/fixture$ ".into();
        let data = b"output\x1b]0;my output\x07\x1b[33mdemo@box:/fixture$ ";
        assert_eq!(
            state.prepare(data, 0, 80, false).as_deref(),
            Some(b"output\r\n\x1b]0;my output\x07\x1b[33mdemo@box:/fixture$ ".as_slice())
        );
        assert_eq!(
            state.prepare(b"output\r\ndemo@box:/fixture$ ", 7, 80, false),
            None
        );
        assert_eq!(state.prepare(b"\xf0\x9f\x90\xb1raw data", 0, 80, false), None);
        state.pending = false;
        assert_eq!(state.prepare(data, 0, 80, false), None);
    }

    #[test]
    fn prompt_break_respects_cursor_motion_modes_and_known_column_zero() {
        let mut state = State {
            prompt: "abc@box$ ".into(),
            pending: true,
            ..Default::default()
        };
        for (prefix, cursor, cols, newline, insert) in [
            (&b"\x1b[10C"[..], 0, 80, false, true),
            (b"\x1b[H\x1b[2J", 5, 80, false, false),
            (b"\x1b[?1049l", 5, 80, false, true),
            (b"\x1b[?2004h", 0, 80, false, false),
            (b"\x1b[r", 5, 80, false, false),
            (b"foo\r", 5, 80, false, false),
            (b"\n", 5, 80, true, false),
            (b"\n", 5, 80, false, true),
            (b"abcd", 0, 4, false, false),
            (b"\n\x1b[10C", 0, 80, false, true),
            (b"x\x1b[3b\x1b[A", 0, 4, false, false),
            (b"x\x1b[0m\t", 0, 80, false, true),
        ] {
            let data = [prefix, state.prompt.as_bytes()].concat();
            let prepared = state.prepare(&data, cursor, cols, newline);
            assert_eq!(prepared.is_some(), insert, "{prefix:?}");
            if insert && prefix == b"\x1b[10C" {
                assert_eq!(prepared.unwrap(), b"\x1b[10C\r\nabc@box$ ");
            }
        }
    }

    #[test]
    fn split_prompt_accepts_only_the_original_suffix_and_keeps_source_boundaries() {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.set_force_prompt_new_line(true);
        engine.feed_bytes(b"user@split:/fixture$ ");
        assert_eq!(
            engine.inner.lock().prompt_line_break.as_ref().unwrap().prompt,
            "user@split:/fixture$ "
        );
        engine.note_prompt_submission("printf tail");
        engine.feed_bytes(b"printf tail\r\n");
        let received = std::time::Instant::now();
        let later = received + std::time::Duration::from_millis(4);
        let mut early = PromptFragment::start(&engine, b"tailuser@sp", received).unwrap();
        assert!(!early.append(
            b"lit:/fixture$ ",
            received + std::time::Duration::from_millis(120)
        ));
        assert!(!early.append(b"echo unrelated", later));
        assert!(!early.append(b"user@split:/fixture$ ", later));
        assert!(early.append(b"\x1b[?2004hlit:", later));
        assert!(!early.complete());
        assert!(early.append(b"/fixture$ ", later));
        assert!(early.complete());
        early.write(&engine);
        assert_eq!(engine.current_cursor_line_text(), "user@split:/fixture$");
        engine.note_prompt_submission("printf next");
        engine.feed_bytes(b"printf next\r\nnextuser@sp");
        engine.feed_bytes(b"lit:/fixture$ ");
        assert_eq!(engine.current_cursor_line_text(), "nextuser@split:/fixture$");
    }

    #[test]
    fn engine_recognizes_commands_and_discards_stale_prompts_when_reconnecting() {
        let engine = TerminalEngine::new(80, 24, 100);
        engine.set_force_prompt_new_line(true);
        engine.feed_bytes(b"dev@host:~$ ");
        engine.note_shell_echo(b"printf 123");
        engine.feed_bytes(b"printf 123");
        engine.note_shell_echo(b"\r");
        engine.feed_bytes(b"\r\n123dev@host:~$ ");
        assert_eq!(engine.current_cursor_line_text(), "dev@host:~$");
        assert!(!engine.inner.lock().prompt_line_break.as_ref().unwrap().pending);
        engine.note_prompt_submission("printf 456");
        engine.feed_bytes(b"printf 456\r\n456");
        engine.feed_bytes(b"dev@host:~$ ");
        assert_eq!(engine.current_cursor_line_text(), "dev@host:~$");
        engine.prepare_reconnect();
        assert!(engine
            .inner
            .lock()
            .prompt_line_break
            .as_ref()
            .unwrap()
            .prompt
            .is_empty());
        engine.set_force_prompt_new_line(false);
        engine.note_prompt_submission("printf 789");
        engine.feed_bytes(b"printf 789\r\n789dev@host:~$ ");
        assert_eq!(engine.current_cursor_line_text(), "789dev@host:~$");
    }
}
