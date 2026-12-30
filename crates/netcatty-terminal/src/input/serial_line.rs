use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Per-connection editor for serial devices that expect completed input lines.
#[derive(Default)]
pub struct SerialLineEditor {
    draft: String,
    sensitive: bool,
}

impl SerialLineEditor {
    pub fn clear(&mut self) {
        self.draft.clear();
        self.sensitive = false;
    }

    pub fn feed(&mut self, input: &str, echo_enabled: bool, sensitive: bool) -> (String, String, bool) {
        let mut wire = String::new();
        let mut echo = String::new();
        let private = self.sensitive || sensitive;
        match input {
            "\x08" | "\x7f" => {
                if let Some((offset, grapheme)) = self.draft.grapheme_indices(true).next_back() {
                    if echo_enabled {
                        echo = "\x08 \x08".repeat(grapheme.width());
                    }
                    self.draft.truncate(offset);
                }
            }
            "\x15" => {
                if echo_enabled {
                    echo = "\x08 \x08".repeat(self.draft.encode_utf16().count());
                }
                self.clear();
            }
            "\x03" => {
                self.clear();
                wire.push('\x03');
                if echo_enabled {
                    echo.push_str("^C\r\n");
                }
            }
            data => {
                if data.contains(['\r', '\n']) {
                    let normalized = data.replace("\r\n", "\r").replace('\n', "\r");
                    for part in normalized.split_inclusive('\r') {
                        if let Some(text) = part.strip_suffix('\r') {
                            self.draft.push_str(text);
                            wire.push_str(&self.draft);
                            wire.push('\r');
                            self.clear();
                            if echo_enabled {
                                echo.push_str(text);
                                echo.push_str("\r\n");
                            }
                        } else {
                            self.draft.push_str(part);
                            self.sensitive |= sensitive;
                            if echo_enabled {
                                echo.push_str(part);
                            }
                        }
                    }
                } else if data.len() > 1 || data.chars().next().is_some_and(|ch| ch >= ' ') {
                    self.draft.push_str(data);
                    self.sensitive |= sensitive;
                    if echo_enabled {
                        echo.push_str(data);
                    }
                }
            }
        }
        (wire, echo, private)
    }
}

#[cfg(test)]
mod tests {
    use super::SerialLineEditor;

    #[test]
    fn buffered_edits_and_multiline_paste_only_send_committed_lines() {
        let mut line = SerialLineEditor::default();
        assert!(line.feed("ab中", true, false).0.is_empty());
        assert_eq!(line.feed("\x7f", true, false).1, "\x08 \x08\x08 \x08");
        assert_eq!(line.feed("c\nnext\r\ntail", true, false).0, "abc\rnext\r");
        assert!(line.feed("\x15", true, false).0.is_empty());
        assert_eq!(line.feed("\r", true, false).0, "\r");
    }

    #[test]
    fn a_sensitive_draft_stays_private_until_it_is_cleared() {
        let mut line = SerialLineEditor::default();
        assert!(line.feed("secret", false, true).0.is_empty());
        assert_eq!(line.feed("\r", false, false), ("secret\r".into(), "".into(), true));
        assert!(line.feed("discard", false, true).0.is_empty());
        line.clear();
        assert_eq!(line.feed("fresh\r", false, false), ("fresh\r".into(), "".into(), false));
    }
}
