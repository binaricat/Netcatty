//! Per-connection classifier for background tab dots. No terminal text is
//! retained, even when an OSC title never terminates.
use super::*;

#[derive(Clone, Copy, Default)]
enum State {
    #[default]
    Text,
    Escape,
    Csi,
    Intermediate,
    Osc,
    OscEscape,
}

#[derive(Default)]
struct ActivityFilter {
    state: State,
    pending: usize,
}

impl ActivityFilter {
    // JS strings count UTF-16 units, including the escape introducer.
    const LIMIT: usize = 64 * 1024;

    fn feed(&mut self, text: &str) -> bool {
        use State::*;
        let mut visible = false;
        for ch in text.chars() {
            self.pending += ch.len_utf16();
            self.state = match (self.state, ch) {
                (Osc, '\x07') | (OscEscape, '\\') => Text,
                (Osc, '\x1b') => OscEscape,
                (Osc, _) => Osc,
                (Escape | OscEscape, ']') => Osc,
                (Escape | OscEscape, '[') => Csi,
                (Escape | OscEscape, '@'..='Z' | '\\'..='_') => Text,
                (Csi, '0'..='?') => Csi,
                (Csi | Intermediate, ' '..='/') => Intermediate,
                (Csi | Intermediate, '@'..='~') => Text,
                (_, '\x1b') => {
                    self.pending = 1;
                    Escape
                }
                _ => {
                    // JS trim ignores BOM but not NEXT LINE.
                    visible |= ch > ' ' && ch != '\x7f' && ch != '\u{feff}'
                        && (ch == '\u{85}' || !ch.is_whitespace());
                    Text
                }
            };
            if matches!(self.state, Text) {
                self.pending = 0;
            }
        }
        if self.pending > Self::LIMIT {
            *self = Self::default();
            return true;
        }
        visible
    }
}

impl TerminalRuntimeCallbacks {
    /// Filter decoded transport output even for the active workspace or an
    /// already marked tab. Only one UI wakeup can be pending per attempt.
    pub(super) fn for_attempt(&self, id: &str, generation: u64, cx: &mut App) -> Self {
        let mut callbacks = self.clone();
        let Some(notify) = callbacks.on_activity.take() else { return callbacks };
        let id = id.to_owned();
        let (tx, rx) = async_channel::bounded(1);
        cx.spawn(async move |cx| {
            while rx.recv().await.is_ok() {
                cx.update(|app| notify(&id, generation, app));
            }
        }).detach();
        let downstream = callbacks.on_output_bytes.take();
        let filter = Mutex::new(ActivityFilter::default());
        callbacks.on_output_bytes = Some(Arc::new(move |id, bytes| {
            if std::str::from_utf8(bytes).is_ok_and(|text| filter.lock().feed(text)) {
                let _ = tx.try_send(());
            }
            if let Some(observer) = &downstream {
                observer(id, bytes);
            }
        }));
        callbacks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn activity_filter_tracks_split_titles_colors_and_visible_text() {
        let mut filter = ActivityFilter::default();
        for frame in ["\x1b]0;title\x07", "\x1b]2;颜色\x1b\\", "\x1b[?25l", "\x1b[1;2 q", "\x1bM"] {
            for (i, _) in frame.char_indices() {
                assert!(!filter.feed(&frame[..i]));
                assert!(!filter.feed(&frame[i..]), "{frame:?} split at {i}");
            }
        }
        assert!(!filter.feed("\r\n\t\x00\x07\x7f\u{feff}\u{3000}"));
        assert!(filter.feed("日志\x1b]0;"));
        assert!(!filter.feed("part\x1b"));
        assert!(filter.feed("\\next\x1b["));
        assert!(!filter.feed("0m"));
    }

    #[test]
    fn activity_filter_bounds_unfinished_sequences_and_resets_only_that_stream() {
        let mut first = ActivityFilter::default();
        let mut second = ActivityFilter::default();
        assert!(!first.feed("\x1b]"));
        assert!(!first.feed(&"🚀".repeat(ActivityFilter::LIMIT / 2 - 1)));
        assert!(second.feed("normal"));
        assert!(first.feed("x"));
        assert!(first.feed("normal"));
        assert!(!first.feed("\x1b["));
        assert!(first.feed(&"0".repeat(ActivityFilter::LIMIT)));
        assert!(first.feed("normal"));
    }
}
