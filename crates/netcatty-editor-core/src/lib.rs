pub mod occurrences;
pub mod scope_edits;
pub mod line_ops;
pub mod word_suggestions;
pub mod save_coordinator;

/// Exact line and character count matching `getTextEditorContentStats`
/// (`components/editor/TextEditorPane.tsx:180-186`):
/// `""` -> `(1, 0)`, `"one\ntwo\n"` -> `(3, 8)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextEditorContentStats {
    pub line_count: usize,
    pub char_count: usize,
}

pub fn get_text_editor_content_stats(content: &str) -> TextEditorContentStats {
    let mut line_count = 1usize;
    for b in content.as_bytes() {
        if *b == b'\n' {
            line_count += 1;
        }
    }
    // Note: JS `content.length` counts UTF-16 code units; for ASCII/BMP this equals `chars().count()`.
    let char_count = content.encode_utf16().count();
    TextEditorContentStats {
        line_count,
        char_count,
    }
}

/// Detected line ending convention for a buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    CrLf,
}

impl LineEnding {
    pub fn detect(content: &str) -> Self {
        if content.contains("\r\n") {
            Self::CrLf
        } else {
            Self::Lf
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Lf => "LF",
            Self::CrLf => "CRLF",
        }
    }

    pub fn convert(content: &str, target: Self) -> String {
        let normalized = content.replace("\r\n", "\n");
        match target {
            Self::Lf => normalized,
            Self::CrLf => normalized.replace('\n', "\r\n"),
        }
    }
}

/// Detect and strip leading UTF-8 BOM (`\u{FEFF}`) when loading, and re-apply on save if present.
pub fn split_utf8_bom(raw: &str) -> (bool, String) {
    if let Some(stripped) = raw.strip_prefix('\u{FEFF}') {
        (true, stripped.to_string())
    } else {
        (false, raw.to_string())
    }
}

pub fn apply_utf8_bom(content: &str, has_bom: bool) -> String {
    if has_bom && !content.starts_with('\u{FEFF}') {
        format!("\u{FEFF}{content}")
    } else {
        content.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_count_utf16_units_and_only_lf_starts_a_line() {
        for (text, lines, units) in [("", 1, 0), ("中🦀\r\nx\r", 2, 7), ("e\u{301}\n", 2, 3)] {
            let stats = get_text_editor_content_stats(text);
            assert_eq!((stats.line_count, stats.char_count), (lines, units));
        }
    }

    #[test]
    fn mixed_endings_convert_without_doubling_cr_or_removing_lone_cr() {
        let text = "a\nb\r\nc\rd\n";
        assert_eq!(LineEnding::detect(text), LineEnding::CrLf);
        assert_eq!(LineEnding::detect("a\rb"), LineEnding::Lf);
        assert_eq!(LineEnding::convert(text, LineEnding::Lf), "a\nb\nc\rd\n");
        assert_eq!(LineEnding::convert(text, LineEnding::CrLf), "a\r\nb\r\nc\rd\r\n");
    }

    #[test]
    fn bom_round_trip_preserves_interior_marks_and_avoids_duplicate_prefixes() {
        for prefix in ["", "\u{feff}"] {
            let raw = format!("{prefix}a\u{feff}b");
            let (marked, body) = split_utf8_bom(&raw);
            assert_eq!(marked, !prefix.is_empty());
            assert_eq!(body, "a\u{feff}b");
            assert_eq!(apply_utf8_bom(&body, marked), raw);
            assert_eq!(apply_utf8_bom(&raw, marked), raw);
        }
    }
}
