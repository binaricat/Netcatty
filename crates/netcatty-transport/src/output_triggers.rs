//! Deferred output-trigger queue (`application/state/useOutputTriggers.ts`).
//!
//! Pending user input is capped at 512 KiB. Dropped input is counted across
//! CRLF boundaries so echoed commands cannot fire `onOutput` scripts.

pub const OUTPUT_TRIGGER_MAX_PENDING_SCAN_BYTES: usize = 512 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct InputEchoLineCounter {
    pub line_count: usize,
    pub has_open_line: bool,
    pub pending_cr: bool,
    pub saw_input: bool,
    pub starts_with_lf: bool,
}

impl InputEchoLineCounter {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn append(&mut self, text: &str) {
        for ch in text.chars() {
            let was_empty = !self.saw_input;
            self.saw_input = true;
            if was_empty && ch == '\n' {
                self.starts_with_lf = true;
            }
            if self.pending_cr {
                self.pending_cr = false;
                if ch == '\n' {
                    continue;
                }
            }
            if ch == '\r' {
                self.line_count += 1;
                self.has_open_line = false;
                self.pending_cr = true;
                continue;
            }
            if ch == '\n' {
                self.line_count += 1;
                self.has_open_line = false;
                continue;
            }
            self.has_open_line = true;
        }
    }

    pub fn absorb(&mut self, source: &InputEchoLineCounter) {
        if !source.saw_input {
            return;
        }
        if !self.saw_input {
            *self = source.clone();
            return;
        }
        let adjustment = usize::from(self.pending_cr && source.starts_with_lf);
        self.line_count += source.line_count.saturating_sub(adjustment);
        self.has_open_line = source.has_open_line;
        self.pending_cr = source.pending_cr;
        self.saw_input = true;
    }

}

/// Official `getInputEchoLineCount`: at least one line when any input was seen,
/// plus one when a line is still open.
pub fn input_echo_line_count(counter: &InputEchoLineCounter) -> usize {
    if !counter.saw_input {
        0
    } else {
        (counter.line_count + usize::from(counter.has_open_line)).max(1)
    }
}

pub const OUTPUT_TRIGGER_SCAN_DELAY: std::time::Duration = std::time::Duration::from_millis(16);
pub const OUTPUT_TRIGGER_SCAN_CHUNK_BYTES: usize = 32 * 1024;
pub const OUTPUT_TRIGGER_SCAN_BYTES_PER_FLUSH: usize = 128 * 1024;
pub const OUTPUT_TRIGGER_SCAN_TIME_BUDGET: std::time::Duration = std::time::Duration::from_millis(4);

#[derive(Debug, Clone, PartialEq, Eq)]
enum QueuedEvent {
    Input(String),
    InputOverflow(InputEchoLineCounter),
    Output(String),
    DroppedOutput(String),
    DroppedOverflow(Option<bool>),
}

/// One unit of work handed to the scanner by [`DeferredOutputTriggerQueue::flush`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueStep {
    Input,
    InputOverflow(usize),
    Output(String),
    DroppedOutput(String),
    DroppedOverflow(Option<bool>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueLimits {
    pub chunk_bytes: usize,
    pub bytes_per_flush: usize,
    pub time_budget: std::time::Duration,
    pub max_pending_output_bytes: usize,
    pub max_pending_input_bytes: usize,
    pub overlap_bytes: usize,
}

impl Default for QueueLimits {
    fn default() -> Self {
        Self {
            chunk_bytes: OUTPUT_TRIGGER_SCAN_CHUNK_BYTES,
            bytes_per_flush: OUTPUT_TRIGGER_SCAN_BYTES_PER_FLUSH,
            time_budget: OUTPUT_TRIGGER_SCAN_TIME_BUDGET,
            max_pending_output_bytes: OUTPUT_TRIGGER_MAX_PENDING_SCAN_BYTES,
            max_pending_input_bytes: OUTPUT_TRIGGER_MAX_PENDING_SCAN_BYTES,
            overlap_bytes: OUTPUT_TRIGGER_SCAN_OVERLAP_BYTES,
        }
    }
}

/// `createDeferredOutputTriggerEventProcessor`: PTY output and local input are queued in arrival
/// order and drained in bounded flushes. Output beyond the pending cap is trimmed oldest-first;
/// the trimmed bytes still drive alternate-screen maintenance, capped per flush.
#[derive(Debug, Clone)]
pub struct DeferredOutputTriggerQueue {
    events: Vec<QueuedEvent>,
    limits: QueueLimits,
    pending_output_bytes: usize,
    pending_dropped_bytes: usize,
    pending_input_bytes: usize,
    dropped_tail: String,
}

const DROPPED_CONTEXT_BYTES: usize = 32;

impl Default for DeferredOutputTriggerQueue {
    fn default() -> Self {
        Self::with_limits(QueueLimits::default())
    }
}

fn split_at_chunk(text: &str, limit: usize) -> usize {
    if text.len() <= limit {
        return text.len();
    }
    let mut end = limit.max(1);
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    end
}

impl DeferredOutputTriggerQueue {
    pub fn with_limits(limits: QueueLimits) -> Self {
        Self {
            events: Vec::new(),
            limits,
            pending_output_bytes: 0,
            pending_dropped_bytes: 0,
            pending_input_bytes: 0,
            dropped_tail: String::new(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn pending_output_bytes(&self) -> usize {
        self.pending_output_bytes
    }

    pub fn pending_input_bytes(&self) -> usize {
        self.pending_input_bytes
    }

    pub fn enqueue_input(&mut self, data: &str) {
        if data.is_empty() {
            return;
        }
        if let Some(QueuedEvent::Input(existing)) = self.events.last_mut() {
            existing.push_str(data);
        } else {
            self.events.push(QueuedEvent::Input(data.to_owned()));
        }
        self.pending_input_bytes += data.len();
        self.trim_pending_input();
    }

    pub fn enqueue_output(&mut self, chunk: &str) {
        if chunk.is_empty() {
            return;
        }
        match self.events.last_mut() {
            Some(QueuedEvent::Output(existing))
                if existing.len() + chunk.len() <= self.limits.bytes_per_flush =>
            {
                existing.push_str(chunk);
            }
            _ => self.events.push(QueuedEvent::Output(chunk.to_owned())),
        }
        self.pending_output_bytes += chunk.len();
        self.trim_pending_output();
    }

    /// Keeps dropped bytes for maintenance while they fit the per-flush budget. Once they do not,
    /// the whole chunk reduces to the alternate-screen state it leaves behind, since a split
    /// escape sequence could otherwise lose its final byte.
    fn retain_dropped(&mut self, dropped: &str) -> (Option<String>, Option<Option<bool>>) {
        let available = self.limits.bytes_per_flush.saturating_sub(self.pending_dropped_bytes);
        let mut probe = self.dropped_tail.clone();
        probe.push_str(dropped);
        let tail_start = probe.len().saturating_sub(DROPPED_CONTEXT_BYTES);
        let tail_start = (tail_start..=probe.len())
            .find(|&index| probe.is_char_boundary(index))
            .unwrap_or(probe.len());
        self.dropped_tail = probe[tail_start..].to_owned();
        if dropped.len() <= available {
            self.pending_dropped_bytes += dropped.len();
            return ((!dropped.is_empty()).then(|| dropped.to_owned()), None);
        }
        (None, Some(alternate_screen_toggle_in(&probe)))
    }

    fn trim_pending_output(&mut self) {
        let max_retained = self.limits.max_pending_output_bytes + self.limits.overlap_bytes;
        if self.pending_output_bytes <= max_retained {
            return;
        }
        let mut bytes_to_drop = self.pending_output_bytes - max_retained;
        let mut index = 0;
        while bytes_to_drop > 0 && index < self.events.len() {
            let QueuedEvent::Output(chunk) = &self.events[index] else {
                index += 1;
                continue;
            };
            let take = split_at_chunk(chunk, bytes_to_drop);
            let (dropped, rest) = chunk.split_at(take);
            let dropped = dropped.to_owned();
            let rest = rest.to_owned();
            bytes_to_drop = bytes_to_drop.saturating_sub(take);
            self.pending_output_bytes -= take;
            let (retained, overflow) = self.retain_dropped(&dropped);
            let mut replacement = Vec::new();
            if let Some(retained) = retained {
                replacement.push(QueuedEvent::DroppedOutput(retained));
            }
            if let Some(overflow) = overflow {
                replacement.push(QueuedEvent::DroppedOverflow(overflow));
            }
            if !rest.is_empty() {
                replacement.push(QueuedEvent::Output(rest));
            }
            let advance = replacement.len();
            self.events.splice(index..=index, replacement);
            index += advance;
        }
    }

    fn trim_pending_input(&mut self) {
        let max_pending = self.limits.max_pending_input_bytes;
        if self.pending_input_bytes <= max_pending {
            return;
        }
        let mut bytes_to_drop = self.pending_input_bytes - max_pending;
        let mut next = Vec::new();
        let mut index = 0;
        while index < self.events.len() {
            if !matches!(self.events[index], QueuedEvent::Input(_)) {
                next.push(self.events[index].clone());
                index += 1;
                continue;
            }
            let mut dropped = InputEchoLineCounter::new();
            let mut retained = String::new();
            while index < self.events.len() {
                let QueuedEvent::Input(data) = &self.events[index] else {
                    break;
                };
                if bytes_to_drop == 0 {
                    retained.push_str(data);
                } else if data.len() <= bytes_to_drop {
                    bytes_to_drop -= data.len();
                    self.pending_input_bytes -= data.len();
                    dropped.append(data);
                } else {
                    let boundary = split_at_chunk(data, bytes_to_drop);
                    let (drop_chunk, keep_chunk) = data.split_at(boundary);
                    self.pending_input_bytes -= drop_chunk.len();
                    dropped.append(drop_chunk);
                    retained.push_str(keep_chunk);
                    bytes_to_drop = 0;
                }
                index += 1;
            }
            if dropped.saw_input {
                if let Some(QueuedEvent::InputOverflow(previous)) = next.last_mut() {
                    previous.absorb(&dropped);
                } else {
                    next.push(QueuedEvent::InputOverflow(dropped));
                }
            }
            if !retained.is_empty() {
                next.push(QueuedEvent::Input(retained));
            }
        }
        self.events = next;
    }

    /// Drains queued work in order until the per-flush byte budget or time budget is spent, or
    /// `handle` returns `false`. Returns true when work remains and another flush is needed.
    pub fn flush(&mut self, started: std::time::Instant, handle: &mut dyn FnMut(QueueStep) -> bool) -> bool {
        let mut processed = 0usize;
        while !self.events.is_empty() {
            let event = self.events.remove(0);
            let keep_going = match event {
                QueuedEvent::Input(data) => {
                    let take = split_at_chunk(&data, self.limits.chunk_bytes);
                    let (_, rest) = data.split_at(take);
                    self.pending_input_bytes -= take;
                    processed += take;
                    if !rest.is_empty() {
                        self.events.insert(0, QueuedEvent::Input(rest.to_owned()));
                    }
                    handle(QueueStep::Input)
                }
                QueuedEvent::InputOverflow(counter) => {
                    let mut merged = counter;
                    for pending in &self.events {
                        match pending {
                            QueuedEvent::Input(data) => merged.append(data),
                            _ => break,
                        }
                    }
                    handle(QueueStep::InputOverflow(input_echo_line_count(&merged)))
                }
                QueuedEvent::Output(chunk) => {
                    let take = split_at_chunk(&chunk, self.limits.chunk_bytes);
                    let (head, rest) = chunk.split_at(take);
                    self.pending_output_bytes -= take;
                    processed += take;
                    if !rest.is_empty() {
                        self.events.insert(0, QueuedEvent::Output(rest.to_owned()));
                    }
                    handle(QueueStep::Output(head.to_owned()))
                }
                QueuedEvent::DroppedOutput(chunk) => {
                    let take = split_at_chunk(&chunk, self.limits.chunk_bytes);
                    let (head, rest) = chunk.split_at(take);
                    self.pending_dropped_bytes -= take;
                    processed += take;
                    if !rest.is_empty() {
                        self.events.insert(0, QueuedEvent::DroppedOutput(rest.to_owned()));
                    }
                    handle(QueueStep::DroppedOutput(head.to_owned()))
                }
                QueuedEvent::DroppedOverflow(toggle) => handle(QueueStep::DroppedOverflow(toggle)),
            };
            if !keep_going {
                break;
            }
            if !self.events.is_empty()
                && (processed >= self.limits.bytes_per_flush
                    || started.elapsed() >= self.limits.time_budget)
            {
                return true;
            }
        }
        !self.events.is_empty()
    }
}

/// Per-session echo suppression. Each uncertain line swallows one output line.
#[derive(Debug, Default)]
pub struct InputEchoSuppressor {
    uncertain_lines: usize,
}

impl InputEchoSuppressor {
    pub fn mark_uncertain(&mut self, line_count: usize) {
        self.uncertain_lines = self.uncertain_lines.saturating_add(line_count);
    }

    pub fn uncertain_lines(&self) -> usize {
        self.uncertain_lines
    }

    /// Returns true when this output line is still inside the echoed input window.
    pub fn consume_output_line(&mut self) -> bool {
        if self.uncertain_lines == 0 {
            return false;
        }
        self.uncertain_lines -= 1;
        true
    }
}

pub const OUTPUT_TRIGGER_SCAN_OVERLAP_BYTES: usize = 64;

/// `createOutputTriggerScanBuffer`: each scan sees the previous window's trailing text so a
/// pattern split across chunks still matches. Offsets are absolute stream byte positions.
#[derive(Debug, Default)]
pub struct OutputTriggerScanBuffer {
    overlap: String,
    consumed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputTriggerScanWindow {
    pub text: String,
    pub min_end_offset: usize,
    pub base_offset: usize,
}

impl OutputTriggerScanBuffer {
    pub fn append(&mut self, chunk: &str) -> OutputTriggerScanWindow {
        let text = format!("{}{}", self.overlap, chunk);
        let window = OutputTriggerScanWindow {
            min_end_offset: self.overlap.len(),
            base_offset: self.consumed - self.overlap.len(),
            text,
        };
        self.consumed += chunk.len();
        let tail_start = window
            .text
            .char_indices()
            .rev()
            .take(OUTPUT_TRIGGER_SCAN_OVERLAP_BYTES.min(window.text.chars().count()))
            .last()
            .map_or(window.text.len(), |(index, _)| index);
        self.overlap = window.text[tail_start..].to_owned();
        window
    }

    pub fn reset(&mut self) {
        self.overlap.clear();
        self.consumed = 0;
    }
}

fn next_char_boundary(text: &str, mut index: usize) -> usize {
    while index < text.len() && !text.is_char_boundary(index) {
        index += 1;
    }
    index
}

/// `findMatchEndingAfter`: the first regex match whose end lies past `min_end_offset`.
/// Returns the matched text and its end offset within `text`.
pub fn find_match_ending_after(regex: &regex::Regex, text: &str, min_end_offset: usize) -> Option<(String, usize)> {
    let mut start = 0;
    while start <= text.len() {
        let found = regex.find_at(text, start)?;
        if found.end() > min_end_offset {
            return Some((found.as_str().to_owned(), found.end()));
        }
        start = next_char_boundary(text, (found.start() + 1).max(found.end()));
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AlternateScreenSequence {
    Complete { len: usize, enter: bool },
    Incomplete,
    Other,
}

fn parse_alternate_screen_sequence(bytes: &[u8]) -> AlternateScreenSequence {
    const PREFIX: &[u8] = b"\x1b[?";
    let shared = bytes.len().min(PREFIX.len());
    if bytes[..shared] != PREFIX[..shared] {
        return AlternateScreenSequence::Other;
    }
    if bytes.len() < PREFIX.len() {
        return AlternateScreenSequence::Incomplete;
    }
    let digits_end = bytes[PREFIX.len()..]
        .iter()
        .position(|byte| !byte.is_ascii_digit())
        .map_or(bytes.len(), |offset| PREFIX.len() + offset);
    if digits_end == bytes.len() {
        return if digits_end - PREFIX.len() <= 4 {
            AlternateScreenSequence::Incomplete
        } else {
            AlternateScreenSequence::Other
        };
    }
    let is_alt_mode = matches!(&bytes[PREFIX.len()..digits_end], b"47" | b"1047" | b"1049");
    match bytes[digits_end] {
        final_byte @ (b'h' | b'l') if is_alt_mode => AlternateScreenSequence::Complete {
            len: digits_end + 1,
            enter: final_byte == b'h',
        },
        _ => AlternateScreenSequence::Other,
    }
}

/// Drops output produced while the terminal is on the alternate screen (`vim`, `top`, `less`).
/// Escape sequences split across chunks are held until the next chunk arrives.
/// The last DECSET alternate-screen toggle in `chunk`: `Some(true)` for enter, `Some(false)` for
/// leave, `None` when the chunk does not change the state.
pub fn alternate_screen_toggle_in(chunk: &str) -> Option<bool> {
    let bytes = chunk.as_bytes();
    let mut toggle = None;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != 0x1b {
            index += 1;
            continue;
        }
        match parse_alternate_screen_sequence(&bytes[index..]) {
            AlternateScreenSequence::Complete { len, enter } => {
                toggle = Some(enter);
                index += len;
            }
            AlternateScreenSequence::Incomplete | AlternateScreenSequence::Other => index += 1,
        }
    }
    toggle
}

#[derive(Debug, Default)]
pub struct AlternateScreenFilter {
    in_alternate_screen: bool,
    pending: String,
}

impl AlternateScreenFilter {
    pub fn filter(&mut self, chunk: &str) -> String {
        let input = format!("{}{}", std::mem::take(&mut self.pending), chunk);
        let bytes = input.as_bytes();
        let mut visible = String::new();
        let mut segment_start = 0;
        let mut index = 0;
        while index < bytes.len() {
            if bytes[index] != 0x1b {
                index += 1;
                continue;
            }
            match parse_alternate_screen_sequence(&bytes[index..]) {
                AlternateScreenSequence::Complete { len, enter } => {
                    if !self.in_alternate_screen {
                        visible.push_str(&input[segment_start..index]);
                    }
                    self.in_alternate_screen = enter;
                    index += len;
                    segment_start = index;
                }
                AlternateScreenSequence::Incomplete => {
                    if !self.in_alternate_screen {
                        visible.push_str(&input[segment_start..index]);
                    }
                    self.pending = input[index..].to_owned();
                    return visible;
                }
                AlternateScreenSequence::Other => index += 1,
            }
        }
        if !self.in_alternate_screen {
            visible.push_str(&input[segment_start..]);
        }
        visible
    }

    pub fn in_alternate_screen(&self) -> bool {
        self.in_alternate_screen
    }

    pub fn set_in_alternate_screen(&mut self, enter: bool) {
        self.in_alternate_screen = enter;
    }

    pub fn reset_pending_escape(&mut self) {
        self.pending.clear();
    }

    pub fn reset(&mut self) {
        self.in_alternate_screen = false;
        self.pending.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn small_limits(chunk: usize, per_flush: usize, pending: usize, overlap: usize) -> QueueLimits {
        QueueLimits {
            chunk_bytes: chunk,
            bytes_per_flush: per_flush,
            time_budget: Duration::from_secs(60),
            max_pending_output_bytes: pending,
            max_pending_input_bytes: pending,
            overlap_bytes: overlap,
        }
    }

    fn drain(queue: &mut DeferredOutputTriggerQueue) -> (Vec<QueueStep>, usize) {
        let mut steps = Vec::new();
        let mut flushes = 0;
        loop {
            flushes += 1;
            let more = queue.flush(Instant::now(), &mut |step| {
                steps.push(step);
                true
            });
            if !more {
                break;
            }
        }
        (steps, flushes)
    }

    fn output(text: &str) -> QueueStep {
        QueueStep::Output(text.to_owned())
    }

    #[test]
    fn counts_crlf_lines_and_merges_repeated_overflows() {
        let mut counter = InputEchoLineCounter::new();
        counter.append("one\r\ntwo\rpartial");
        assert!(counter.pending_cr || counter.has_open_line);
        assert!(input_echo_line_count(&counter) >= 2);

        let mut more = InputEchoLineCounter::new();
        more.append("\nthree\n");
        counter.absorb(&more);
        assert!(input_echo_line_count(&counter) >= 3);
    }

    #[test]
    fn output_coalesces_while_preserving_input_order() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(1024, 1024, 1024, 0));
        queue.enqueue_output("he");
        queue.enqueue_output("llo");
        queue.enqueue_input("cmd");
        queue.enqueue_output("world");
        let (steps, _) = drain(&mut queue);
        assert_eq!(steps, vec![output("hello"), QueueStep::Input, output("world")]);
    }

    #[test]
    fn large_output_splits_into_chunks_and_yields_per_flush_budget() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(4, 8, 1024, 0));
        queue.enqueue_output("abcdefghijkl");
        let mut first = Vec::new();
        let more = queue.flush(Instant::now(), &mut |step| {
            first.push(step);
            true
        });
        assert_eq!(first, vec![output("abcd"), output("efgh")]);
        assert!(more, "budget reached, so another flush is scheduled");
        let (rest, flushes) = drain(&mut queue);
        assert_eq!(rest, vec![output("ijkl")]);
        assert_eq!(flushes, 1);
    }

    #[test]
    fn large_input_splits_and_yields_per_flush_budget() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(4, 8, 1024, 0));
        queue.enqueue_input("abcdefghijkl");
        let mut inputs = 0;
        let more = queue.flush(Instant::now(), &mut |step| {
            assert_eq!(step, QueueStep::Input);
            inputs += 1;
            true
        });
        assert_eq!(inputs, 2);
        assert!(more);
        assert_eq!(queue.pending_input_bytes(), 4);
    }

    #[test]
    fn flush_stops_when_handler_asks_to_stop_and_keeps_the_rest_queued() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(1024, 1024, 1024, 0));
        queue.enqueue_output("first");
        queue.enqueue_input("typed");
        queue.enqueue_output("second");
        let mut seen = Vec::new();
        let more = queue.flush(Instant::now(), &mut |step| {
            seen.push(step);
            false
        });
        assert_eq!(seen, vec![output("first")]);
        assert!(more);
        let (rest, _) = drain(&mut queue);
        assert_eq!(rest, vec![QueueStep::Input, output("second")]);
    }

    #[test]
    fn pending_output_is_capped_with_overlap_and_keeps_the_newest_bytes() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(4, 64, 8, 4));
        queue.enqueue_output(&"x".repeat(80));
        queue.enqueue_output("READY");
        assert_eq!(queue.pending_output_bytes(), 12);
        let (steps, _) = drain(&mut queue);
        let text: String = steps
            .iter()
            .filter_map(|step| match step {
                QueueStep::Output(chunk) => Some(chunk.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text.len(), 12);
        assert!(text.ends_with("READY"));
    }

    #[test]
    fn trimmed_output_is_kept_for_alternate_screen_maintenance_in_queue_order() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(1024, 64, 4, 0));
        queue.enqueue_output("\x1b[?1049h");
        queue.enqueue_output("abcdefgh");
        assert_eq!(queue.pending_output_bytes(), 4);
        let (steps, _) = drain(&mut queue);
        assert_eq!(
            steps,
            vec![
                QueueStep::DroppedOutput("\x1b[?1".to_owned()),
                QueueStep::DroppedOutput("049habcd".to_owned()),
                output("efgh"),
            ]
        );
    }

    #[test]
    fn whole_dropped_output_keeps_its_order_before_the_retained_tail() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(1024, 64, 8, 0));
        queue.enqueue_output("\x1b[?1049h");
        queue.enqueue_output("abcdefgh");
        let (steps, _) = drain(&mut queue);
        assert_eq!(
            steps,
            vec![QueueStep::DroppedOutput("\x1b[?1049h".to_owned()), output("abcdefgh")]
        );
    }

    #[test]
    fn dropped_maintenance_past_its_budget_reduces_to_the_alternate_screen_toggle() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(1024, 4, 4, 0));
        queue.enqueue_output("\x1b[?1049h");
        queue.enqueue_output("zzzzzzzz");
        let (steps, _) = drain(&mut queue);
        assert_eq!(
            steps,
            vec![
                QueueStep::DroppedOutput("\x1b[?1".to_owned()),
                QueueStep::DroppedOverflow(Some(true)),
                QueueStep::DroppedOverflow(Some(true)),
                output("zzzz"),
            ]
        );
    }

    #[test]
    fn input_past_the_cap_reports_dropped_echo_lines_before_retained_input() {
        let mut queue = DeferredOutputTriggerQueue::with_limits(small_limits(1024, 1024, 4, 0));
        queue.enqueue_input("abcdefgh");
        queue.enqueue_input("ij");
        assert_eq!(queue.pending_input_bytes(), 4);
        let (steps, _) = drain(&mut queue);
        assert_eq!(steps, vec![QueueStep::InputOverflow(1), QueueStep::Input]);
    }

    #[test]
    fn scan_window_overlaps_previous_tail_and_skips_matches_inside_it() {
        let mut buffer = OutputTriggerScanBuffer::default();
        let first = buffer.append("prefix DEPLOY_");
        assert_eq!(first.min_end_offset, 0);
        assert_eq!(first.base_offset, 0);
        let second = buffer.append("READY_1\n");
        let re = regex::Regex::new(r"DEPLOY_READY_\d+").unwrap();
        assert_eq!(
            find_match_ending_after(&re, &second.text, second.min_end_offset),
            Some(("DEPLOY_READY_1".to_owned(), 21))
        );
        assert_eq!(second.base_offset, 0);
        let third = buffer.append("tail");
        assert!(third.min_end_offset > 0);
        assert!(find_match_ending_after(&re, &third.text, third.min_end_offset).is_none());
        assert!(find_match_ending_after(&re, "DEPLOY_READY_9", 13).is_some());
    }

    #[test]
    fn alternate_screen_filter_hides_output_between_enter_and_leave_even_when_split() {
        let mut filter = AlternateScreenFilter::default();
        assert_eq!(filter.filter("before\x1b[?10"), "before");
        assert_eq!(filter.filter("49h hidden"), "");
        assert!(filter.in_alternate_screen());
        assert_eq!(filter.filter(" still \x1b[?1049l after"), " after");
        assert!(!filter.in_alternate_screen());
        assert_eq!(filter.filter("\x1b[?25h visible"), "\x1b[?25h visible");
    }

    #[test]
    fn alternate_screen_toggle_reports_the_last_transition() {
        assert_eq!(alternate_screen_toggle_in("plain"), None);
        assert_eq!(alternate_screen_toggle_in("\x1b[?1049h x \x1b[?1049l"), Some(false));
        assert_eq!(alternate_screen_toggle_in("\x1b[?47h"), Some(true));
        assert_eq!(alternate_screen_toggle_in("\x1b[?1049"), None);
    }

    #[test]
    fn five_hundred_twelve_kib_cap_counts_more_than_1024_lines() {
        let mut queue = DeferredOutputTriggerQueue::default();
        let line = "echo hello\n";
        let mut total = 0usize;
        while total < OUTPUT_TRIGGER_MAX_PENDING_SCAN_BYTES + line.len() * 1100 {
            queue.enqueue_input(line);
            total += line.len();
        }
        assert!(queue.pending_input_bytes() <= OUTPUT_TRIGGER_MAX_PENDING_SCAN_BYTES);
        let mut dropped = 0usize;
        loop {
            let more = queue.flush(Instant::now(), &mut |step| {
                if let QueueStep::InputOverflow(count) = step {
                    dropped += count;
                }
                true
            });
            if !more {
                break;
            }
        }
        assert!(dropped > 1024, "dropped line count was {dropped}");

        let mut suppressor = InputEchoSuppressor::default();
        suppressor.mark_uncertain(dropped);
        let mut swallowed = 0;
        for _ in 0..dropped {
            assert!(suppressor.consume_output_line());
            swallowed += 1;
        }
        assert!(!suppressor.consume_output_line());
        assert_eq!(swallowed, dropped);
    }
}
