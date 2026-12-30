//! Clean Markdown + safe-HTML README renderer matching Electron `PluginReadme.tsx`:
//! - Only displays images bound to this exact catalog release.
//! - Renders HTML headings (`<h1>`..`<h6>`), `<summary>`, and `<table>` rows cleanly
//! - Renders Markdown headings, horizontal rules, fenced code blocks, GFM tables,
//!   blockquotes, ordered/unordered lists, and cleaned inline paragraphs
//! - Never dumps raw `<p>`, `<picture>`, `<source>`, `<img>`, `<td>`, or `<strong>` markup.

use gpui_kit::*;

use crate::theme::{MONO_FONT_FAMILY, NetcattyTokens};

mod pictures;

enum ReadmeBlock {
    Pictures(Vec<pictures::Picture>),
    Heading { level: u8, text: String },
    Paragraph(String),
    Quote(String),
    ListItem { marker: String, text: String },
    CodeBlock(String),
    Divider,
    Table { headers: Vec<String>, rows: Vec<Vec<String>> },
}

pub(super) fn render_readme_content(
    markdown: &str, tokens: &NetcattyTokens, entry: &netcatty_domain::plugin_market::CatalogEntry,
    source: &str, origin: &str, dark: usize,
) -> AnyElement {
    pictures::Article::new(markdown, entry, source, origin, dark == 1, *tokens).into_any_element()
}

fn render_blocks(blocks: Vec<ReadmeBlock>, tokens: &NetcattyTokens, images: &pictures::Images) -> AnyElement {
    if blocks.is_empty() {
        return div().into_any_element();
    }

    let mut root = div().w_full().min_w_0().flex().flex_col().gap(px(10.0));
    for block in blocks {
        match block {
            ReadmeBlock::Pictures(row) => {
                root = root.child(div().w_full().flex().flex_row().gap(px(10.))
                    .children(row.into_iter().map(|pic| {
                        div().flex_1().min_w_0().child(pictures::element(pic, images))
                    })));
            }
            ReadmeBlock::Heading { level, text } => {
                let (size, lh, pt) = match level {
                    1 => (18.0, 26.0, 6.0),
                    2 => (15.5, 22.0, 8.0),
                    _ => (14.0, 20.0, 4.0),
                };
                root = root.child(
                    div()
                        .pt(px(pt))
                        .text_size(px(size))
                        .line_height(px(lh))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(tokens.foreground)
                        .child(text),
                );
            }
            ReadmeBlock::Paragraph(text) => {
                root = root.child(
                    div()
                        .text_size(px(13.5))
                        .line_height(px(21.0))
                        .text_color(tokens.muted_foreground)
                        .child(text),
                );
            }
            ReadmeBlock::Quote(text) => {
                root = root.child(
                    div()
                        .pl(px(12.0))
                        .py(px(2.0))
                        .border_l_2()
                        .border_color(tokens.border)
                        .text_size(px(13.0))
                        .line_height(px(20.0))
                        .text_color(tokens.muted_foreground)
                        .child(text),
                );
            }
            ReadmeBlock::ListItem { marker, text } => {
                root = root.child(
                    div()
                        .pl(px(8.0))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(8.0))
                        .text_size(px(13.5))
                        .line_height(px(21.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(tokens.muted_foreground)
                                .child(marker),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_color(tokens.muted_foreground)
                                .child(text),
                        ),
                );
            }
            ReadmeBlock::CodeBlock(code) => {
                root = root.child(
                    div()
                        .w_full()
                        .p(px(12.0))
                        .rounded(px(6.0))
                        .bg(tokens.muted.alpha(0.40))
                        .font_family(MONO_FONT_FAMILY)
                        .text_size(px(12.0))
                        .line_height(px(18.0))
                        .text_color(tokens.foreground.alpha(0.92))
                        .child(code),
                );
            }
            ReadmeBlock::Divider => {
                root = root.child(
                    div()
                        .my(px(4.0))
                        .h(px(1.0))
                        .w_full()
                        .bg(tokens.border.alpha(0.55)),
                );
            }
            ReadmeBlock::Table { headers, rows } => {
                let mut table = div()
                    .w_full()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(tokens.border.alpha(0.55))
                    .overflow_hidden()
                    .flex()
                    .flex_col();
                if !headers.is_empty() {
                    table = table.child(
                        div()
                            .w_full()
                            .px(px(10.0))
                            .py(px(7.0))
                            .bg(tokens.muted.alpha(0.35))
                            .border_b_1()
                            .border_color(tokens.border.alpha(0.50))
                            .flex()
                            .flex_row()
                            .gap(px(12.0))
                            .children(headers.into_iter().map(|cell| {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(tokens.foreground)
                                    .child(cell)
                            })),
                    );
                }
                let row_count = rows.len();
                for (idx, row) in rows.into_iter().enumerate() {
                    let mut row_el = div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap(px(12.0))
                        .children(row.into_iter().map(|cell| {
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.0))
                                .line_height(px(17.0))
                                .text_color(tokens.muted_foreground)
                                .child(cell)
                        }));
                    if idx + 1 < row_count {
                        row_el = row_el.border_b_1().border_color(tokens.border.alpha(0.35));
                    }
                    table = table.child(row_el);
                }
                root = root.child(table);
            }
        }
    }

    root.into_any_element()
}

fn parse_readme_blocks(markdown: &str, dark: bool) -> Vec<ReadmeBlock> {
    let cleaned_src = strip_html_comments(markdown);
    let lines: Vec<&str> = cleaned_src.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() && blocks.len() < 160 {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Fenced code block
        if trimmed.starts_with("```") {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i].trim_end().to_owned());
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            if !code_lines.is_empty() {
                blocks.push(ReadmeBlock::CodeBlock(code_lines.join("\n")));
            }
            continue;
        }

        // Select one variant per picture, including multiline HTML.
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("<picture") && !lower.contains("</picture>") {
            if let Some(end) = lines[i..].iter().take(32)
                .position(|line| line.to_ascii_lowercase().contains("</picture>")) {
                let row = pictures::extract(&lines[i..=i + end].join("\n"), dark);
                if !row.is_empty() { blocks.push(ReadmeBlock::Pictures(row)); }
                i += end + 1;
                continue;
            }
        }
        // HTML <table> ... </table>
        if trimmed.to_ascii_lowercase().starts_with("<table") {
            let mut raw_html = String::new();
            while i < lines.len() {
                raw_html.push_str(lines[i]);
                raw_html.push('\n');
                let lower = lines[i].to_ascii_lowercase();
                i += 1;
                if lower.contains("</table>") {
                    break;
                }
            }
            let row = pictures::extract(&raw_html, dark);
            if !row.is_empty() { blocks.push(ReadmeBlock::Pictures(row)); }
            if let Some(table_block) = parse_html_table(&raw_html) {
                blocks.push(table_block);
            }
            continue;
        }

        let row = pictures::extract(trimmed, dark);
        if !row.is_empty() {
            blocks.push(ReadmeBlock::Pictures(row));
        }

        // HTML heading <h1..6>...</h1..6>
        if let Some((level, text)) = parse_html_heading_line(trimmed) {
            if !text.is_empty() {
                blocks.push(ReadmeBlock::Heading { level, text });
            }
            i += 1;
            continue;
        }

        // HTML <summary>...</summary>
        if trimmed.to_ascii_lowercase().starts_with("<summary") {
            let text = clean_text_line(trimmed);
            if !text.is_empty() {
                blocks.push(ReadmeBlock::Heading { level: 3, text });
            }
            i += 1;
            continue;
        }

        // Skip standalone structural HTML wrapper lines (<details>, </details>, <p ...>, </p>, <picture>, <source>, <img ...>)
        if trimmed.starts_with('<') && trimmed.ends_with('>') && clean_text_line(trimmed).is_empty() {
            i += 1;
            continue;
        }

        // Horizontal rule
        if is_horizontal_rule(trimmed) {
            blocks.push(ReadmeBlock::Divider);
            i += 1;
            continue;
        }

        // Markdown heading
        if let Some((level, rest)) = parse_md_heading(trimmed) {
            let text = clean_text_line(rest);
            if !text.is_empty() {
                blocks.push(ReadmeBlock::Heading { level, text });
            }
            i += 1;
            continue;
        }

        // GFM Markdown table
        if trimmed.starts_with('|')
            && i + 1 < lines.len()
            && is_md_table_separator(lines[i + 1].trim())
        {
            let headers = split_md_table_row(trimmed);
            i += 2;
            let mut rows = Vec::new();
            let mut screenshots = Vec::new();
            while i < lines.len() {
                let row_line = lines[i].trim();
                if !row_line.starts_with('|') {
                    break;
                }
                let cells = split_md_table_row(row_line);
                let pictures = pictures::extract(row_line, dark);
                if !pictures.is_empty() && screenshots.len() < 32 {
                    screenshots.push(ReadmeBlock::Pictures(pictures));
                }
                if cells.iter().any(|text| !text.is_empty()) {
                    rows.push(cells);
                }
                i += 1;
            }
            if !headers.is_empty() || !rows.is_empty() {
                blocks.push(ReadmeBlock::Table { headers, rows });
            }
            blocks.extend(screenshots);
            continue;
        }

        // Blockquote
        if let Some(rest) = trimmed.strip_prefix("> ") {
            let text = clean_text_line(rest);
            if !text.is_empty() {
                blocks.push(ReadmeBlock::Quote(text));
            }
            i += 1;
            continue;
        }

        // Bullet list item
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("+ "))
        {
            let text = clean_text_line(rest);
            if !text.is_empty() {
                blocks.push(ReadmeBlock::ListItem {
                    marker: "•".to_owned(),
                    text,
                });
            }
            i += 1;
            continue;
        }

        // Ordered list item (`1. ...`)
        if let Some((num, rest)) = parse_ordered_list_item(trimmed) {
            let text = clean_text_line(rest);
            if !text.is_empty() {
                blocks.push(ReadmeBlock::ListItem {
                    marker: format!("{num}."),
                    text,
                });
            }
            i += 1;
            continue;
        }

        // Regular paragraph (or inline HTML text line)
        let text = clean_text_line(trimmed);
        if !text.is_empty() {
            blocks.push(ReadmeBlock::Paragraph(text));
        }
        i += 1;
    }

    blocks
}

fn strip_html_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn parse_html_heading_line(line: &str) -> Option<(u8, String)> {
    let lower = line.to_ascii_lowercase();
    for level in 1..=6u8 {
        let prefix = format!("<h{level}");
        if lower.starts_with(&prefix) {
            let after = lower.as_bytes().get(prefix.len()).copied();
            if matches!(after, Some(b'>' | b' ')) {
                return Some((level, clean_text_line(line)));
            }
        }
    }
    None
}

fn parse_html_table(raw_html: &str) -> Option<ReadmeBlock> {
    let mut headers = Vec::new();
    let mut rows = Vec::new();

    for tr_chunk in split_case_insensitive(raw_html, "<tr") {
        let Some(tr_body_start) = tr_chunk.find('>') else {
            continue;
        };
        let tr_body = &tr_chunk[tr_body_start + 1..];
        let tr_body = match tr_body.to_ascii_lowercase().find("</tr>") {
            Some(end) => &tr_body[..end],
            None => tr_body,
        };

        let mut th_cells = Vec::new();
        for th_chunk in split_case_insensitive(tr_body, "<th") {
            if let Some(start) = th_chunk.find('>') {
                let inner = &th_chunk[start + 1..];
                let inner = match inner.to_ascii_lowercase().find("</th>") {
                    Some(end) => &inner[..end],
                    None => inner,
                };
                let text = clean_html_cell(inner);
                if !text.is_empty() {
                    th_cells.push(text);
                }
            }
        }
        if !th_cells.is_empty() && headers.is_empty() {
            headers = th_cells;
            continue;
        }

        let mut td_cells = Vec::new();
        for td_chunk in split_case_insensitive(tr_body, "<td") {
            if let Some(start) = td_chunk.find('>') {
                let inner = &td_chunk[start + 1..];
                let inner = match inner.to_ascii_lowercase().find("</td>") {
                    Some(end) => &inner[..end],
                    None => inner,
                };
                let text = clean_html_cell(inner);
                if !text.is_empty() {
                    td_cells.push(text);
                }
            }
        }
        if !td_cells.is_empty() {
            rows.push(td_cells);
        }
    }

    if headers.is_empty() && rows.is_empty() {
        None
    } else {
        Some(ReadmeBlock::Table { headers, rows })
    }
}

fn split_case_insensitive<'a>(haystack: &'a str, needle_lower: &str) -> Vec<&'a str> {
    let lower = haystack.to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut offset = 0;
    while let Some(pos) = lower[offset..].find(needle_lower) {
        let start = offset + pos + needle_lower.len();
        let next = lower[start..]
            .find(needle_lower)
            .map(|p| start + p)
            .unwrap_or(haystack.len());
        parts.push(&haystack[start..next]);
        offset = next;
    }
    parts
}

fn clean_html_cell(raw: &str) -> String {
    let with_breaks = raw
        .replace("<br>", " — ")
        .replace("<br/>", " — ")
        .replace("<br />", " — ")
        .replace("<BR>", " — ");
    let cleaned = clean_text_line(&with_breaks);
    cleaned
        .trim_start_matches("— ")
        .trim_end_matches(" —")
        .trim()
        .to_owned()
}

fn parse_md_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
        Some((hashes as u8, &line[hashes + 1..]))
    } else {
        None
    }
}

fn is_horizontal_rule(line: &str) -> bool {
    let compact: String = line.chars().filter(|c| !c.is_whitespace()).collect();
    compact.len() >= 3
        && (compact.chars().all(|c| c == '-')
            || compact.chars().all(|c| c == '*')
            || compact.chars().all(|c| c == '_'))
}

fn is_md_table_separator(line: &str) -> bool {
    line.starts_with('|')
        && line.contains("---")
        && line
            .chars()
            .all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t'))
}

fn split_md_table_row(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('|')
        .split('|')
        .map(clean_text_line)
        .collect()
}

fn parse_ordered_list_item(line: &str) -> Option<(&str, &str)> {
    let digits = line.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && line.as_bytes().get(digits) == Some(&b'.') && line.as_bytes().get(digits + 1) == Some(&b' ') {
        Some((&line[..digits], &line[digits + 2..]))
    } else {
        None
    }
}

/// Strip HTML tags, convert inline markdown (`[label](url)`, `**bold**`, `` `code` ``),
/// and decode HTML entities into clean readable text.
fn clean_text_line(raw: &str) -> String {
    let no_tags = strip_html_tags(raw);
    let no_md = strip_inline_markdown(&no_tags);
    let decoded = decode_html_entities(&no_md);
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '<' {
            // Check if this looks like an HTML tag (`<letter`, `</letter`, `<!`)
            let is_tag = chars
                .peek()
                .is_some_and(|next| next.is_ascii_alphabetic() || matches!(next, '/' | '!'));
            if is_tag {
                let mut found_end = false;
                for inner in chars.by_ref() {
                    if inner == '>' {
                        found_end = true;
                        break;
                    }
                }
                if found_end {
                    out.push(' ');
                    continue;
                }
            }
        }
        out.push(ch);
    }
    out
}

fn strip_inline_markdown(input: &str) -> String {
    // Strip markdown images `![alt](url)` and turn links `[label](url)` into `label`
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let is_img = bytes[i] == b'!' && bytes.get(i + 1) == Some(&b'[');
        if is_img || bytes[i] == b'[' {
            let start = if is_img { i + 2 } else { i + 1 };
            if let Some(close_bracket_rel) = input[start..].find(']') {
                let close_bracket = start + close_bracket_rel;
                if bytes.get(close_bracket + 1) == Some(&b'(') {
                    if let Some(close_paren_rel) = input[close_bracket + 2..].find(')') {
                        if !is_img {
                            out.push_str(&input[start..close_bracket]);
                        }
                        i = close_bracket + 2 + close_paren_rel + 1;
                        continue;
                    }
                }
            }
        }
        if let Some(ch) = input[i..].chars().next() {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    out.replace("**", "")
        .replace("__", "")
        .replace("~~", "")
        .replace('`', "")
}

fn decode_html_entities(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ")
        .replace("&middot;", "·")
        .replace("&mdash;", "—")
        .replace("&ndash;", "–")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn plugin_readme_strips_html_picture_and_parses_headings_tables_and_markdown() {
        let sample = r#"
<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/plugin-icon-dark.svg">
    <img src="assets/plugin-icon-light.svg" alt="Netcatty Database" width="84">
  </picture>
</p>
<h1 align="center">Netcatty Database</h1>
<p align="center"><strong>Enterprise &amp; native IDE.</strong></p>
<table>
  <tr><td><picture><img src="a.svg"></picture><br><strong>PostgreSQL</strong><br><sub>PG Wire v3</sub></td></tr>
</table>
---
## Install
1. Open [Netcatty](https://example.com) and run `install`.
"#;
        let blocks = parse_readme_blocks(sample, false);
        assert!(blocks.iter().any(|b| matches!(b, ReadmeBlock::Heading { level: 1, text } if text == "Netcatty Database")));
        assert!(blocks.iter().any(|b| matches!(b, ReadmeBlock::Paragraph(t) if t == "Enterprise & native IDE.")));
        assert!(blocks.iter().any(|b| matches!(b, ReadmeBlock::Table { rows, .. } if rows.iter().flatten().any(|c| c.contains("PostgreSQL")))));
        assert!(blocks.iter().any(|b| matches!(b, ReadmeBlock::Divider)));
        assert!(blocks.iter().any(|b| matches!(b, ReadmeBlock::ListItem { marker, text } if marker == "1." && text == "Open Netcatty and run install.")));
        for block in &blocks {
            let texts: Vec<&str> = match block {
                ReadmeBlock::Heading { text, .. }
                | ReadmeBlock::Paragraph(text)
                | ReadmeBlock::Quote(text)
                | ReadmeBlock::ListItem { text, .. }
                | ReadmeBlock::CodeBlock(text) => vec![text.as_str()],
                ReadmeBlock::Pictures(_) | ReadmeBlock::Divider => vec![],
                ReadmeBlock::Table { headers, rows } => headers
                    .iter()
                    .map(String::as_str)
                    .chain(rows.iter().flatten().map(String::as_str))
                    .collect(),
            };
            for t in texts {
                assert!(!t.contains("<p"), "raw HTML leaked: {t}");
                assert!(!t.contains("<picture"), "raw HTML leaked: {t}");
                assert!(!t.contains("<source"), "raw HTML leaked: {t}");
                assert!(!t.contains("<img"), "raw HTML leaked: {t}");
            }
        }
    }
}
