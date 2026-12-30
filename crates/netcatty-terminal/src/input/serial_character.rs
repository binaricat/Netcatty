use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Tracks the editable tail of character-mode serial input while the cursor is known there.
pub struct SerialCharacterEditor {
    tail: String,
    at_tail: bool,
}

impl Default for SerialCharacterEditor {
    fn default() -> Self {
        Self { tail: String::new(), at_tail: true }
    }
}

impl SerialCharacterEditor {
    pub fn has_pending_input(&self) -> bool { !self.tail.is_empty() }

    pub fn clear(&mut self) {
        self.tail.clear();
        self.at_tail = true;
    }

    fn record_text(&mut self, data: &str) {
        let text = without_brackets(data).unwrap_or(data);
        if let Some(last_end) = text.rfind(['\r', '\n']) {
            self.clear();
            self.tail.push_str(&text[last_end + 1..]);
        } else {
            if self.tail.is_empty() && (printable(text) || without_brackets(data).is_some()) {
                self.at_tail = true;
            }
            self.tail.push_str(text);
        }
    }

    pub fn insert_editable(&mut self, data: &str, echo: bool) -> String {
        self.record_text(data);
        if echo { format_echo(without_brackets(data).unwrap_or(data)) } else { String::new() }
    }

    pub fn feed(
        &mut self,
        data: &str,
        echo: bool,
        ctrl_h: bool,
        wire_width: impl FnOnce(&str) -> usize,
    ) -> (String, String) {
        if matches!(data, "\x08" | "\x7f") {
            let mut count = 1;
            let mut cells = 1;
            if let Some((offset, last)) = self.tail.grapheme_indices(true).next_back() {
                if self.at_tail {
                    count = wire_width(last).max(1);
                    cells = last.width();
                }
                self.tail.truncate(offset);
            }
            let byte = if ctrl_h && data == "\x7f" { "\x08" } else { data };
            let echo = if echo { "\x08 \x08".repeat(cells) } else { String::new() };
            return (byte.repeat(count), echo);
        }
        if matches!(data, "\x03" | "\x15") {
            self.clear();
        } else if printable(data) || data.contains(['\r', '\n']) || without_brackets(data).is_some() {
            self.record_text(data);
        } else {
            self.at_tail = false;
        }
        (data.to_owned(), if echo { format_echo(data) } else { String::new() })
    }
}

fn printable(data: &str) -> bool {
    data.chars().next().is_some_and(|ch| ch >= ' ' && ch != '\x7f')
}

fn without_brackets(data: &str) -> Option<&str> {
    data.strip_prefix("\x1b[200~")?.strip_suffix("\x1b[201~")
}

fn format_echo(data: &str) -> String {
    if data == "\x03" {
        return "^C".into();
    }
    if !matches!(data, "\r" | "\n") && !printable(data) && data.len() <= 1 {
        return String::new();
    }
    data.replace("\r\n", "\n").replace('\r', "\n").replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::SerialCharacterEditor;

    #[test]
    fn pending_serial_bytes_clear_only_when_the_input_is_erased_or_submitted() {
        for end in ["\x7f", "\x15", "\x03", "\r"] {
            let mut editor = SerialCharacterEditor::default();
            assert!(!editor.has_pending_input());
            editor.insert_editable("中", false);
            assert!(editor.has_pending_input());
            editor.feed(end, false, true, |_| 2);
            assert!(!editor.has_pending_input());
        }
    }

    #[test]
    fn character_backspace_uses_wire_bytes_and_display_cells_independently() {
        let mut editor = SerialCharacterEditor::default();
        assert_eq!(editor.insert_editable("\x1b[200~中\x1b[201~", true), "中");
        assert_eq!(editor.feed("\x7f", true, true, |_| 2), ("\x08\x08".into(), "\x08 \x08\x08 \x08".into()));
        assert_eq!(editor.feed("\r", true, true, str::len).1, "\r\n");
    }

    #[test]
    fn editing_after_cursor_movement_keeps_the_erase_at_one_byte() {
        let mut editor = SerialCharacterEditor::default();
        editor.insert_editable("中", false);
        editor.feed("\x1b[D", false, true, str::len);
        editor.insert_editable("中", false);
        assert_eq!(editor.feed("\x7f", false, true, str::len).0, "\x08");
        editor.clear();
        editor.insert_editable("中", false);
        assert_eq!(editor.feed("\x7f", false, false, str::len).0, "\x7f\x7f\x7f");
    }
}
