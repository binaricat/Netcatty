//! Monaco Monarch carries the lexical state between lines, even if the next
//! request starts part way through a line (scroll, minimap or bracket scan).
use super::*;

impl LexicalHighlighter {
    pub(super) fn set_document(&mut self, text: &Rope, first_changed: usize) {
        self.states.get_mut().truncate(first_changed);
        self.text = text.clone();
    }

    pub(super) fn multiline(&self, range: &Range<usize>, open: &str, close: &str) -> Vec<Span> {
        let first = self.text.offset_to_point(range.start).row;
        let end = self.text.offset_to_point(range.end);
        let limit = end.row + usize::from(end.column != 0);
        let mut states = self.states.borrow_mut();
        let mut row = first.min(states.len());
        let mut state = row.checked_sub(1).map(|i| states[i]).unwrap_or_default();
        let mut output = Vec::new();
        // Bound temporary allocations when opening a document near the end.
        while row < limit {
            let mut offset = self.text.line_start_offset(row);
            let next = (row + 128).min(limit);
            let stop = if next >= self.text.lines_len() {
                self.text.len()
            } else {
                self.text.line_start_offset(next)
            };
            let chunk = self.text.slice(offset..stop).to_string();
            for line in chunk.split_inclusive('\n') {
                let visible = row >= first;
                if visible
                    || state != ContextKind::Code
                    || line.contains(open)
                    || (self.language == "xml" && line.contains("<![CDATA["))
                    || (self.language == "powershell" && line.contains('@'))
                {
                    state = self.scan_line(line, open, close, state, |span, kind| {
                        if visible {
                            output.push((offset + span.start..offset + span.end, kind));
                        }
                    });
                }
                if row == states.len() {
                    states.push(state);
                }
                row += 1;
                offset += line.len();
            }
            if row < next {
                break;
            }
        }
        output
    }

    fn scan_line(
        &self,
        line: &str,
        open: &str,
        close: &str,
        state: ContextKind,
        mut emit: impl FnMut(Range<usize>, &'static str),
    ) -> ContextKind {
        use ContextKind::*;
        let mut cursor = 0;
        match state {
            HereSingle | HereDouble => {
                let marker = if state == HereSingle { "'@" } else { "\"@" };
                let tail = line.trim_start();
                if !tail.starts_with(marker) {
                    Self::powershell_string(line, 0, state == HereDouble, &mut emit);
                    return state;
                }
                cursor = line.len() - tail.len() + marker.len();
                emit(0..cursor, "string");
            }
            Cdata => {
                let Some(end) = line.find("]]>") else {
                    return Cdata;
                };
                cursor = end + 3;
                emit(end..cursor, "punctuation.delimiter");
            }
            Comment => {
                let Some(end) = line.find(close) else {
                    emit(0..line.len(), "comment");
                    return Comment;
                };
                cursor = end + close.len();
                emit(0..cursor, "comment");
            }
            Code => {}
        }
        while let Some(m) = self.tokens.captures_at(line, cursor) {
            let token = m.get(0).unwrap();
            cursor = token.end();
            if token.as_str() == "<![CDATA[" {
                emit(token.range(), "punctuation.delimiter");
                let Some(end) = line[cursor..].find("]]>") else {
                    return Cdata;
                };
                cursor += end + 3;
                emit(cursor - 3..cursor, "punctuation.delimiter");
            } else if token.as_str() == open {
                // In F# (*) references the multiplication operator.
                if open == "(*" && line[cursor..].starts_with(')') {
                    continue;
                }
                let Some(end) = line[cursor..].find(close) else {
                    emit(token.start()..line.len(), "comment");
                    return Comment;
                };
                cursor += end + close.len();
                emit(token.start()..cursor, "comment");
            } else if self.language == "powershell" && matches!(token.as_str(), "@'" | "@\"") {
                emit(token.start()..line.len(), "string");
                return if token.as_str() == "@'" {
                    HereSingle
                } else {
                    HereDouble
                };
            } else if self.language == "powershell" && m.name("string").is_some() {
                Self::powershell_string(
                    token.as_str(),
                    token.start(),
                    token.as_str().starts_with('"'),
                    &mut emit,
                );
            } else if let Some(kind) = ["comment", "string", "variable", "keyword", "number"]
                .into_iter()
                .find(|kind| m.name(kind).is_some())
            {
                emit(token.range(), kind);
            }
        }
        Code
    }

    fn powershell_string(
        text: &str,
        offset: usize,
        expand: bool,
        emit: &mut impl FnMut(Range<usize>, &'static str),
    ) {
        static SUBTOKEN: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
            Regex::new(r"`(?:x[\da-fA-F]{1,4}|u[\da-fA-F]{4}|U[\da-fA-F]{8}|.)|\$[a-zA-Z_0-9]+")
                .unwrap()
        });
        let mut start = 0;
        for part in SUBTOKEN.find_iter(text) {
            let kind = if part.as_str().starts_with('`') {
                "string.escape"
            } else if expand {
                "variable"
            } else {
                continue;
            };
            if start < part.start() {
                emit(offset + start..offset + part.start(), "string");
            }
            emit(offset + part.start()..offset + part.end(), kind);
            start = part.end();
        }
        if start < text.len() {
            emit(offset + start..offset + text.len(), "string");
        }
    }
}

#[cfg(test)]
#[path = "multiline_lexer_tests.rs"]
mod tests;
