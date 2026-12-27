//! Notes reading blocks, inline spans and line-addressed outline entries.
mod history;
pub use history::NoteHistory;

pub mod clipboard_paste;
pub use clipboard_paste::{convert_html_to_markdown, looks_like_html};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    Heading { level: u8, text: String },
    CodeBlock { language: Option<String>, lines: Vec<String> },
    OrderedListItem { marker: String, text: String },
    UnorderedListItem { text: String },
    TaskListItem { checked: bool, text: String },
    Blockquote { lines: Vec<String> },
    MathBlock { source: String, rendered: String },
    HorizontalRule,
    Paragraph { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Text(String),
    Code(String),
    Bold(String),
    Italic(String),
    Strikethrough(String),
    Link { label: String, url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteHeading {
    pub level: u8,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteHeadingItem {
    pub id: String,
    pub level: u8,
    pub text: String,
    pub line: usize,
}

pub fn normalize_note_heading_text(value: &str) -> String {
    // ECMAScript \s includes a pasted BOM but excludes NEXT LINE (U+0085).
    value
        .split(|ch: char| ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}'))
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

mod outline;
pub use outline::extract_note_headings;

/// Extract headings (`#` .. `######`) outside fenced code blocks for the Table of Contents outline.
pub fn extract_markdown_headings(markdown: &str) -> Vec<NoteHeading> {
    extract_note_headings(markdown)
        .into_iter()
        .map(|h| NoteHeading {
            level: h.level,
            text: h.text,
        })
        .collect()
}

/// Parse Markdown into structured blocks suitable for clean GPUI rendering.
pub fn parse_markdown_blocks(markdown: &str) -> Vec<MarkdownBlock> {
    let mut blocks = Vec::new();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0;

    while i < lines.len() {
        let raw = lines[i];
        let trimmed = raw.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block (``` or ~~~)
        if let Some(fence_char) = if trimmed.starts_with("```") {
            Some("```")
        } else if trimmed.starts_with("~~~") {
            Some("~~~")
        } else {
            None
        } {
            let lang_str = trimmed[fence_char.len()..].trim();
            let language = if lang_str.is_empty() {
                None
            } else {
                Some(lang_str.to_string())
            };
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                if lines[i].trim().starts_with(fence_char) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i].to_string());
                i += 1;
            }
            if language
                .as_deref()
                .is_some_and(|l| l.eq_ignore_ascii_case("math") || l.eq_ignore_ascii_case("latex"))
            {
                let source = code_lines.join("\n");
                let rendered = render_latex_math(&source);
                blocks.push(MarkdownBlock::MathBlock { source, rendered });
            } else {
                blocks.push(MarkdownBlock::CodeBlock {
                    language,
                    lines: code_lines,
                });
            }
            continue;
        }

        // Display math block ($$...$$ single-line or multi-line)
        if let Some(after_open) = trimmed.strip_prefix("$$") {
            if let Some(inline_body) = after_open.strip_suffix("$$") {
                if !inline_body.trim().is_empty() {
                    let source = inline_body.trim().to_string();
                    let rendered = render_latex_math(&source);
                    blocks.push(MarkdownBlock::MathBlock { source, rendered });
                    i += 1;
                    continue;
                }
            }
            let mut math_lines = Vec::new();
            if !after_open.trim().is_empty() {
                math_lines.push(after_open.trim().to_string());
            }
            i += 1;
            while i < lines.len() {
                let t = lines[i].trim();
                if let Some(before_close) = t.strip_suffix("$$") {
                    if !before_close.trim().is_empty() {
                        math_lines.push(before_close.trim().to_string());
                    }
                    i += 1;
                    break;
                }
                math_lines.push(lines[i].to_string());
                i += 1;
            }
            let source = math_lines.join("\n").trim().to_string();
            let rendered = render_latex_math(&source);
            blocks.push(MarkdownBlock::MathBlock { source, rendered });
            continue;
        }

        // Horizontal rule (---, ***, ___)
        if is_horizontal_rule(trimmed) {
            blocks.push(MarkdownBlock::HorizontalRule);
            i += 1;
            continue;
        }

        // ATX Heading (# .. ######)
        if let Some((level, text)) = parse_atx_heading(trimmed) {
            blocks.push(MarkdownBlock::Heading {
                level,
                text: text.to_string(),
            });
            i += 1;
            continue;
        }

        // Blockquote (> ...)
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                let qt = lines[i].trim();
                if let Some(rest) = qt.strip_prefix('>') {
                    quote_lines.push(rest.trim_start().to_string());
                    i += 1;
                } else {
                    break;
                }
            }
            blocks.push(MarkdownBlock::Blockquote { lines: quote_lines });
            continue;
        }

        // Task list item (- [ ] / - [x])
        if let Some((checked, text)) = parse_task_list_item(trimmed) {
            blocks.push(MarkdownBlock::TaskListItem {
                checked,
                text: text.to_string(),
            });
            i += 1;
            continue;
        }

        // Unordered list item (- / * / +)
        if let Some(text) = parse_unordered_list_item(trimmed) {
            blocks.push(MarkdownBlock::UnorderedListItem {
                text: text.to_string(),
            });
            i += 1;
            continue;
        }

        // Ordered list item (1. / 2) ...)
        if let Some((marker, text)) = parse_ordered_list_item(trimmed) {
            blocks.push(MarkdownBlock::OrderedListItem {
                marker,
                text: text.to_string(),
            });
            i += 1;
            continue;
        }

        // Paragraph: merge consecutive plain lines until blank line or next block construct
        let mut para_lines = vec![trimmed.to_string()];
        i += 1;
        while i < lines.len() {
            let next = lines[i].trim();
            if next.is_empty()
                || next.starts_with("```")
                || next.starts_with("~~~")
                || next.starts_with('>')
                || is_horizontal_rule(next)
                || parse_atx_heading(next).is_some()
                || parse_task_list_item(next).is_some()
                || parse_unordered_list_item(next).is_some()
                || parse_ordered_list_item(next).is_some()
            {
                break;
            }
            para_lines.push(next.to_string());
            i += 1;
        }
        blocks.push(MarkdownBlock::Paragraph {
            text: para_lines.join(" "),
        });
    }

    blocks
}

fn is_horizontal_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() < 3 {
        return false;
    }
    compact.chars().all(|c| c == '-')
        || compact.chars().all(|c| c == '*')
        || compact.chars().all(|c| c == '_')
}

fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = &line[hashes..];
    if !rest.starts_with(' ') && !rest.is_empty() {
        return None;
    }
    let text = rest.trim().trim_end_matches('#').trim();
    Some((hashes as u8, text))
}

fn parse_task_list_item(line: &str) -> Option<(bool, &str)> {
    let rest = line
        .strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))?;
    if let Some(after) = rest.strip_prefix("[x] ").or_else(|| rest.strip_prefix("[X] ")) {
        Some((true, after.trim()))
    } else if let Some(after) = rest.strip_prefix("[ ] ") {
        Some((false, after.trim()))
    } else {
        None
    }
}

fn parse_unordered_list_item(line: &str) -> Option<&str> {
    line.strip_prefix("- ")
        .or_else(|| line.strip_prefix("* "))
        .or_else(|| line.strip_prefix("+ "))
        .map(str::trim)
}

fn parse_ordered_list_item(line: &str) -> Option<(String, &str)> {
    let digits_len = line.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits_len == 0 {
        return None;
    }
    let rest = &line[digits_len..];
    if let Some(after) = rest.strip_prefix(". ") {
        Some((format!("{}.", &line[..digits_len]), after.trim()))
    } else if let Some(after) = rest.strip_prefix(") ") {
        Some((format!("{})", &line[..digits_len]), after.trim()))
    } else {
        None
    }
}

/// Parse inline Markdown spans: `` `code` ``, `**bold**`, `__bold__`, `*italic*`, `~~strike~~`, `[label](url)`.
pub fn parse_inline_spans(input: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    let flush_plain = |plain: &mut String, spans: &mut Vec<InlineSpan>| {
        if !plain.is_empty() {
            spans.push(InlineSpan::Text(std::mem::take(plain)));
        }
    };

    while i < bytes.len() {
        let rest = &input[i..];

        // Inline code: `...`
        if rest.starts_with('`') {
            if let Some(end) = rest[1..].find('`') {
                if end > 0 {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Code(rest[1..1 + end].to_string()));
                    i += end + 2;
                    continue;
                }
            }
        }

        // Bold: **...** or __...__
        if rest.starts_with("**") || rest.starts_with("__") {
            let delim = &rest[..2];
            if let Some(end) = rest[2..].find(delim) {
                if end > 0 {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Bold(rest[2..2 + end].to_string()));
                    i += end + 4;
                    continue;
                }
            }
        }

        // Strikethrough: ~~...~~
        if rest.starts_with("~~") {
            if let Some(end) = rest[2..].find("~~") {
                if end > 0 {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Strikethrough(rest[2..2 + end].to_string()));
                    i += end + 4;
                    continue;
                }
            }
        }

        // Link: [label](url)
        if rest.starts_with('[') {
            if let Some(close_bracket) = rest[1..].find(']') {
                let after_bracket = &rest[close_bracket + 2..];
                if let Some(after_paren) = after_bracket.strip_prefix('(') {
                    if let Some(close_paren) = after_paren.find(')') {
                        let label = &rest[1..1 + close_bracket];
                        let url = &after_paren[..close_paren];
                        if !label.is_empty() && !url.is_empty() {
                            flush_plain(&mut plain, &mut spans);
                            spans.push(InlineSpan::Link {
                                label: label.to_string(),
                                url: url.to_string(),
                            });
                            i += close_bracket + 2 + 1 + close_paren + 1;
                            continue;
                        }
                    }
                }
            }
        }

        // Italic: *...*
        if rest.starts_with('*') && !rest.starts_with("**") {
            if let Some(end) = rest[1..].find('*') {
                if end > 0 {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Italic(rest[1..1 + end].to_string()));
                    i += end + 2;
                    continue;
                }
            }
        }

        // Regular UTF-8 char
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }

    flush_plain(&mut plain, &mut spans);
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_block_parser_handles_headings_lists_code_quotes_hr() {
        let md = "\
# Runbook Title

1. Drain traffic via `envoy-drain --grace 30s`
- Verify health
- [x] Notify on-call

```bash
systemctl status app
```

> Confirm **zero** errors

---

Final paragraph.";

        let blocks = parse_markdown_blocks(md);
        assert_eq!(
            blocks[0],
            MarkdownBlock::Heading {
                level: 1,
                text: "Runbook Title".into(),
            }
        );
        assert_eq!(
            blocks[1],
            MarkdownBlock::OrderedListItem {
                marker: "1.".into(),
                text: "Drain traffic via `envoy-drain --grace 30s`".into(),
            }
        );
        assert_eq!(
            blocks[2],
            MarkdownBlock::UnorderedListItem {
                text: "Verify health".into(),
            }
        );
        assert_eq!(
            blocks[3],
            MarkdownBlock::TaskListItem {
                checked: true,
                text: "Notify on-call".into(),
            }
        );
        assert_eq!(
            blocks[4],
            MarkdownBlock::CodeBlock {
                language: Some("bash".into()),
                lines: vec!["systemctl status app".into()],
            }
        );
        assert_eq!(
            blocks[5],
            MarkdownBlock::Blockquote {
                lines: vec!["Confirm **zero** errors".into()],
            }
        );
        assert_eq!(blocks[6], MarkdownBlock::HorizontalRule);
        assert_eq!(
            blocks[7],
            MarkdownBlock::Paragraph {
                text: "Final paragraph.".into(),
            }
        );

        let headings = extract_markdown_headings(md);
        assert_eq!(headings.len(), 1);
        assert_eq!(headings[0].text, "Runbook Title");
    }

    #[test]
    fn markdown_inline_parser_handles_code_bold_italic_links() {
        let spans = parse_inline_spans("Run `check -t` with **zero** *downtime* [docs](https://netcatty.app)");
        assert_eq!(
            spans,
            vec![
                InlineSpan::Text("Run ".into()),
                InlineSpan::Code("check -t".into()),
                InlineSpan::Text(" with ".into()),
                InlineSpan::Bold("zero".into()),
                InlineSpan::Text(" ".into()),
                InlineSpan::Italic("downtime".into()),
                InlineSpan::Text(" ".into()),
                InlineSpan::Link {
                    label: "docs".into(),
                    url: "https://netcatty.app".into(),
                },
            ]
        );
    }

    #[test]
    fn vault536_math_block_and_latex_renderer() {
        let md = "Intro\n\n$$E = mc^2 + \\sqrt{a^2 + b^2}$$\n\n```math\n\\frac{\\alpha + \\beta}{2} \\le \\infty\n```\n";
        let blocks = parse_markdown_blocks(md);
        assert!(matches!(
            &blocks[1],
            MarkdownBlock::MathBlock { rendered, .. } if rendered.contains("mc²") && rendered.contains('√')
        ));
        assert!(matches!(
            &blocks[2],
            MarkdownBlock::MathBlock { rendered, .. } if rendered.contains('α') && rendered.contains('β') && rendered.contains('≤') && rendered.contains('∞')
        ));
    }
}

/// Convert common LaTeX math expressions into clean typographic Unicode math
/// for display in Notes Reading mode (`vault-536` / `vault-618` / `vault-628`).
pub fn render_latex_math(latex: &str) -> String {
    let mut s = latex.trim().to_string();
    // Expand \frac{a}{b} -> (a)/(b)
    while let Some(idx) = s.find("\\frac{") {
        let rest = &s[idx + 6..];
        let Some((num, after_num)) = take_braced(rest) else {
            break;
        };
        if !after_num.starts_with('{') {
            break;
        }
        let Some((den, tail)) = take_braced(&after_num[1..]) else {
            break;
        };
        let replacement = format!("({num})/({den})");
        s = format!("{}{}{}", &s[..idx], replacement, tail);
    }
    // Expand \sqrt{x} -> √(x)
    while let Some(idx) = s.find("\\sqrt{") {
        let rest = &s[idx + 6..];
        let Some((inner, tail)) = take_braced(rest) else {
            break;
        };
        s = format!("{}√({}){}", &s[..idx], inner, tail);
    }
    const SYMBOLS: &[(&str, &str)] = &[
        ("\\alpha", "α"), ("\\beta", "β"), ("\\gamma", "γ"), ("\\delta", "δ"),
        ("\\epsilon", "ε"), ("\\theta", "θ"), ("\\lambda", "λ"), ("\\mu", "μ"),
        ("\\pi", "π"), ("\\sigma", "σ"), ("\\tau", "τ"), ("\\phi", "φ"),
        ("\\omega", "ω"), ("\\Delta", "Δ"), ("\\Sigma", "Σ"), ("\\Omega", "Ω"),
        ("\\infty", "∞"), ("\\sum", "∑"), ("\\prod", "∏"), ("\\int", "∫"),
        ("\\partial", "∂"), ("\\nabla", "∇"), ("\\pm", "±"), ("\\times", "×"),
        ("\\cdot", "·"), ("\\div", "÷"), ("\\leq", "≤"), ("\\le", "≤"),
        ("\\geq", "≥"), ("\\ge", "≥"), ("\\neq", "≠"), ("\\ne", "≠"),
        ("\\approx", "≈"), ("\\equiv", "≡"), ("\\to", "→"), ("\\rightarrow", "→"),
        ("\\leftarrow", "←"), ("\\Rightarrow", "⇒"), ("\\in", "∈"), ("\\notin", "∉"),
        ("\\subset", "⊂"), ("\\cup", "∪"), ("\\cap", "∩"), ("\\forall", "∀"),
        ("\\exists", "∃"),
    ];
    for (pat, sym) in SYMBOLS {
        s = s.replace(pat, sym);
    }
    // Convert simple ^digit and _digit to Unicode super/subscripts
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '^' && i + 1 < chars.len() {
            if let Some(sup) = to_superscript(chars[i + 1]) {
                out.push(sup);
                i += 2;
                continue;
            }
        }
        if chars[i] == '_' && i + 1 < chars.len() {
            if let Some(sub) = to_subscript(chars[i + 1]) {
                out.push(sub);
                i += 2;
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

fn take_braced(s: &str) -> Option<(&str, &str)> {
    let mut depth = 1usize;
    for (idx, ch) in s.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[..idx], &s[idx + 1..]));
                }
            }
            _ => {}
        }
    }
    None
}

fn to_superscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '⁰', '1' => '¹', '2' => '²', '3' => '³', '4' => '⁴',
        '5' => '⁵', '6' => '⁶', '7' => '⁷', '8' => '⁸', '9' => '⁹',
        '+' => '⁺', '-' => '⁻', 'n' => 'ⁿ', 'i' => 'ⁱ',
        _ => return None,
    })
}

fn to_subscript(c: char) -> Option<char> {
    Some(match c {
        '0' => '₀', '1' => '₁', '2' => '₂', '3' => '₃', '4' => '₄',
        '5' => '₅', '6' => '₆', '7' => '₇', '8' => '₈', '9' => '₉',
        '+' => '₊', '-' => '₋', 'i' => 'ᵢ', 'n' => 'ₙ',
        _ => return None,
    })
}
