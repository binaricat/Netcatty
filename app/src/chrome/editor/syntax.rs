//! Custom syntax highlighters for Nginx and INI + unified `InputHighlighterFactory`
//! delegating Tree-sitter languages to `gpui_kit::component::highlighter::SyntaxHighlighter`.
//!
//! Ports the official Monarch Nginx grammar (`infrastructure/monaco/nginxLanguage.ts:7-66`):
//! - Directives in `root` state -> `keyword`
//! - `#` line comments -> `comment`
//! - `$var` / `${var}` variables -> `variable`
//! - Quoted strings (`"..."`, `'...'`) with `\.` escapes -> `string` / `string.escape`
//! - `{}` braces -> `punctuation.bracket` (+ block fold ranges)
//! - `;` delimiters -> `punctuation.delimiter`

#[path = "extra_languages.rs"]
mod extra_languages;
use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::highlighter::{LanguageRegistry, SyntaxHighlighter};
use gpui_kit::component::input::{
    EditorState, FoldRange, HighlightStyleResolver, InputEdit, InputHighlighter,
    InputHighlighterFactory, Rope,
};
use gpui_kit::{Context, HighlightStyle, SharedString, Window};

/// Semantic token kinds emitted by `tokenize_nginx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NginxTokenKind {
    Keyword,
    Comment,
    Variable,
    String,
    StringEscape,
    CurlyBrace,
    Delimiter,
}

impl NginxTokenKind {
    pub fn semantic_name(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Comment => "comment",
            Self::Variable => "variable",
            Self::String => "string",
            Self::StringEscape => "string.escape",
            Self::CurlyBrace => "punctuation.bracket",
            Self::Delimiter => "punctuation.delimiter",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NginxToken {
    pub range: Range<usize>,
    pub kind: NginxTokenKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NginxLexerState {
    Root,
    Arguments,
    DoubleQuoted,
    SingleQuoted,
}

fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

// Monarch uses ECMAScript \s, which includes BOM and excludes NEL.
fn nginx_whitespace(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

/// Parse `$var` or `${var}` starting at `pos` (where `bytes[pos] == b'$'`).
/// Returns the end byte index if matched.
fn match_nginx_variable(bytes: &[u8], pos: usize) -> Option<usize> {
    if bytes.get(pos) != Some(&b'$') {
        return None;
    }
    if bytes.get(pos + 1) == Some(&b'{') {
        let mut end = pos + 2;
        while end < bytes.len() && is_word_byte(bytes[end]) {
            end += 1;
        }
        if end > pos + 2 && bytes.get(end) == Some(&b'}') {
            return Some(end + 1);
        }
        return None;
    }
    let mut end = pos + 1;
    while end < bytes.len() && is_word_byte(bytes[end]) {
        end += 1;
    }
    if end > pos + 1 {
        Some(end)
    } else {
        None
    }
}

/// Tokenize Nginx config text following the exact Monarch state machine in
/// `infrastructure/monaco/nginxLanguage.ts:7-50`.
pub fn tokenize_nginx(text: &str) -> Vec<NginxToken> {
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut state = NginxLexerState::Root;
    let mut return_state = NginxLexerState::Root;
    let mut tokens = Vec::new();

    while i < len {
        if bytes[i] == b'\\' {
            // Monarch's escape rule only matches a character on the same line.
            // An unfinished escape still consumes the slash, even while typing.
            let start = i;
            i += 1;
            if let Some(ch) = text[i..].chars().next().filter(|ch| !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}')) {
                i += ch.len_utf8();
                tokens.push(NginxToken {
                    range: start..i,
                    kind: NginxTokenKind::StringEscape,
                });
            }
            continue;
        }
        match state {
            NginxLexerState::Root | NginxLexerState::Arguments => {
                let b = bytes[i];
                let ch = text[i..].chars().next().unwrap();
                if nginx_whitespace(ch) {
                    i += ch.len_utf8();
                    continue;
                }
                if b == b'#' {
                    let start = i;
                    while i < len && !matches!(bytes[i], b'\r' | b'\n') {
                        i += 1;
                    }
                    tokens.push(NginxToken {
                        range: start..i,
                        kind: NginxTokenKind::Comment,
                    });
                    continue;
                }
                if b == b'{' || b == b'}' {
                    tokens.push(NginxToken {
                        range: i..i + 1,
                        kind: NginxTokenKind::CurlyBrace,
                    });
                    i += 1;
                    state = NginxLexerState::Root;
                    continue;
                }
                if b == b';' {
                    tokens.push(NginxToken {
                        range: i..i + 1,
                        kind: NginxTokenKind::Delimiter,
                    });
                    i += 1;
                    state = NginxLexerState::Root;
                    continue;
                }
                if b == b'$' {
                    if let Some(end) = match_nginx_variable(bytes, i) {
                        tokens.push(NginxToken {
                            range: i..end,
                            kind: NginxTokenKind::Variable,
                        });
                        i = end;
                        continue;
                    }
                    i += 1;
                    continue;
                }
                if b == b'"' {
                    tokens.push(NginxToken {
                        range: i..i + 1,
                        kind: NginxTokenKind::String,
                    });
                    i += 1;
                    return_state = state;
                    state = NginxLexerState::DoubleQuoted;
                    continue;
                }
                if b == b'\'' {
                    tokens.push(NginxToken {
                        range: i..i + 1,
                        kind: NginxTokenKind::String,
                    });
                    i += 1;
                    return_state = state;
                    state = NginxLexerState::SingleQuoted;
                    continue;
                }

                // Bare word: directive keyword in Root, plain argument in Arguments
                let start = i;
                for ch in text[start..].chars() {
                    if nginx_whitespace(ch) || matches!(ch, '{' | '}' | ';' | '#' | '"' | '\'' | '\\' | '$') {
                        break;
                    }
                    i += ch.len_utf8();
                }
                if state == NginxLexerState::Root {
                    tokens.push(NginxToken {
                        range: start..i,
                        kind: NginxTokenKind::Keyword,
                    });
                    state = NginxLexerState::Arguments;
                }
            }
            NginxLexerState::DoubleQuoted | NginxLexerState::SingleQuoted => {
                let quote = if state == NginxLexerState::DoubleQuoted {
                    b'"'
                } else {
                    b'\''
                };
                let b = bytes[i];
                if b == b'$' {
                    if let Some(end) = match_nginx_variable(bytes, i) {
                        tokens.push(NginxToken {
                            range: i..end,
                            kind: NginxTokenKind::Variable,
                        });
                        i = end;
                        continue;
                    }
                    tokens.push(NginxToken {
                        range: i..i + 1,
                        kind: NginxTokenKind::String,
                    });
                    i += 1;
                    continue;
                }
                if b == quote {
                    tokens.push(NginxToken {
                        range: i..i + 1,
                        kind: NginxTokenKind::String,
                    });
                    i += 1;
                    state = return_state;
                    continue;
                }
                let start = i;
                while i < len && bytes[i] != quote && bytes[i] != b'\\' && bytes[i] != b'$' {
                    let ch_len = text[i..].chars().next().map_or(1, char::len_utf8);
                    i += ch_len;
                }
                tokens.push(NginxToken {
                    range: start..i,
                    kind: NginxTokenKind::String,
                });
            }
        }
    }

    tokens
}

/// Compute brace-delimited multi-line fold ranges for Nginx configs.
pub fn compute_nginx_fold_ranges(text: &str) -> Vec<FoldRange> {
    let tokens = tokenize_nginx(text);
    let mut line_starts = vec![0usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            line_starts.push(idx + 1);
        }
    }
    let byte_to_line = |offset: usize| -> usize {
        match line_starts.binary_search(&offset) {
            Ok(line) => line,
            Err(next) => next.saturating_sub(1),
        }
    };

    let mut stack: Vec<usize> = Vec::new();
    let mut folds = Vec::new();
    for tok in tokens {
        if tok.kind != NginxTokenKind::CurlyBrace {
            continue;
        }
        let ch = text.as_bytes().get(tok.range.start).copied();
        if ch == Some(b'{') {
            stack.push(byte_to_line(tok.range.start));
        } else if ch == Some(b'}') {
            if let Some(start_line) = stack.pop() {
                let end_line = byte_to_line(tok.range.start);
                if end_line > start_line {
                    folds.push(FoldRange::new(start_line, end_line));
                }
            }
        }
    }
    folds.sort_by_key(|f| (f.start_line, f.end_line));
    folds
}

/// Semantic token kinds for INI / generic `.conf` files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IniTokenKind {
    Comment,
    Section,
    Key,
    Operator,
    String,
}

impl IniTokenKind {
    pub fn semantic_name(self) -> &'static str {
        match self {
            Self::Comment => "comment",
            Self::Section => "keyword",
            Self::Key => "property",
            Self::Operator => "operator",
            Self::String => "string",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniToken {
    pub range: Range<usize>,
    pub kind: IniTokenKind,
}

/// Lightweight INI/conf tokenizer (`[section]`, `key = value`, `#`/`;` comments).
pub fn tokenize_ini(text: &str) -> Vec<IniToken> {
    let mut tokens = Vec::new();
    let mut line_start = 0usize;
    for raw_line in text.split_inclusive('\n') {
        let line = raw_line.trim_end_matches(['\r', '\n']);
        let leading_ws = line.len() - line.trim_start().len();
        let trimmed = &line[leading_ws..];
        let trimmed_start = line_start + leading_ws;

        if trimmed.starts_with('#') || trimmed.starts_with(';') {
            tokens.push(IniToken {
                range: trimmed_start..line_start + line.len(),
                kind: IniTokenKind::Comment,
            });
        } else if trimmed.starts_with('[') {
            if let Some(close) = trimmed.find(']') {
                tokens.push(IniToken {
                    range: trimmed_start..trimmed_start + close + 1,
                    kind: IniTokenKind::Section,
                });
            }
        } else if let Some(eq_idx) = trimmed.find('=').or_else(|| trimmed.find(':')) {
            let key_part = trimmed[..eq_idx].trim_end();
            if !key_part.is_empty() {
                tokens.push(IniToken {
                    range: trimmed_start..trimmed_start + key_part.len(),
                    kind: IniTokenKind::Key,
                });
            }
            let op_pos = trimmed_start + eq_idx;
            tokens.push(IniToken {
                range: op_pos..op_pos + 1,
                kind: IniTokenKind::Operator,
            });
            let val_raw = &trimmed[eq_idx + 1..];
            let val_ws = val_raw.len() - val_raw.trim_start().len();
            let val_start = op_pos + 1 + val_ws;
            let val = &val_raw[val_ws..];
            if !val.is_empty() {
                tokens.push(IniToken {
                    range: val_start..val_start + val.len(),
                    kind: IniTokenKind::String,
                });
            }
        }
        line_start += raw_line.len();
    }
    tokens
}

fn spans_to_styles(
    spans: &[(Range<usize>, &'static str)],
    range: &Range<usize>,
    resolver: &dyn HighlightStyleResolver,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut out = Vec::new();
    let mut cursor = range.start;

    for (tok_range, semantic) in spans {
        if tok_range.end <= range.start {
            continue;
        }
        if tok_range.start >= range.end {
            break;
        }
        let s = tok_range.start.max(range.start);
        let e = tok_range.end.min(range.end);
        if s > cursor {
            out.push((cursor..s, HighlightStyle::default()));
        }
        if e > s {
            let style = resolver.style(semantic).unwrap_or_default();
            out.push((s..e, style));
            cursor = e;
        }
    }

    if cursor < range.end {
        out.push((cursor..range.end, HighlightStyle::default()));
    }
    out
}

struct NginxInputHighlighter {
    spans: Vec<(Range<usize>, &'static str)>,
}

impl NginxInputHighlighter {
    fn new() -> Self {
        Self { spans: Vec::new() }
    }
}

impl InputHighlighter for NginxInputHighlighter {
    fn language(&self) -> SharedString {
        SharedString::from("nginx")
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        let content = text.to_string();
        self.spans = tokenize_nginx(&content)
            .into_iter()
            .map(|t| (t.range, t.kind.semantic_name()))
            .collect();
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        spans_to_styles(&self.spans, range, resolver)
    }

    fn fold_ranges(&self, text: &Rope) -> Vec<FoldRange> {
        compute_nginx_fold_ranges(&text.to_string())
    }
}

struct IniInputHighlighter {
    spans: Vec<(Range<usize>, &'static str)>,
}

impl IniInputHighlighter {
    fn new() -> Self {
        Self { spans: Vec::new() }
    }
}

impl InputHighlighter for IniInputHighlighter {
    fn language(&self) -> SharedString {
        SharedString::from("ini")
    }

    fn update(
        &mut self,
        _edit: Option<InputEdit>,
        text: &Rope,
        _folding: bool,
        _window: &mut Window,
        _cx: &mut Context<EditorState>,
    ) {
        let content = text.to_string();
        self.spans = tokenize_ini(&content)
            .into_iter()
            .map(|t| (t.range, t.kind.semantic_name()))
            .collect();
    }

    fn styles(
        &self,
        range: &Range<usize>,
        resolver: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        spans_to_styles(&self.spans, range, resolver)
    }

    fn fold_ranges(&self, _text: &Rope) -> Vec<FoldRange> {
        Vec::new()
    }
}

#[path = "structural.rs"]
mod structural;
use structural::TreeSitterDelegateHighlighter;

/// Unified highlighter factory supporting custom Nginx & INI grammars plus all built-in
/// Tree-sitter grammars in `gpui-component`.
pub fn editor_highlighter_factory() -> InputHighlighterFactory {
    factory_with_invalidation(Rc::new(|| {}))
}

pub(super) fn factory_with_invalidation(invalidate: Rc<dyn Fn()>) -> InputHighlighterFactory {
    Rc::new(move |language| match language {
        "nginx" => Some(Box::new(NginxInputHighlighter::new()) as Box<dyn InputHighlighter>),
        "ini" => Some(Box::new(IniInputHighlighter::new()) as Box<dyn InputHighlighter>),
        // The registry maps SCSS to CSS. Keep its dedicated variables and region markers.
        // gpui-component 0.12 registers the Swift grammar with an empty highlights query.
        other if !matches!(other, "scss" | "swift") && LanguageRegistry::singleton().language(other).is_some() => {
            Some(Box::new(TreeSitterDelegateHighlighter::new(other, invalidate.clone())) as Box<dyn InputHighlighter>)
        }
        other => extra_languages::LexicalHighlighter::new(other)
            .map(|parser| Box::new(parser) as Box<dyn InputHighlighter>),
    })
}
