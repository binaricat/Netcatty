//! Pure HTML-to-Markdown clipboard paste conversion (`domain/notes/clipboardPaste.ts`).

/// Returns true if the clipboard string looks like HTML markup worth converting to Markdown.
pub fn looks_like_html(input: &str) -> bool {
    let trimmed = input.trim();
    if !trimmed.contains('<') || !trimmed.contains('>') {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    [
        "<img ",
        "<img\n",
        "<img\t",
        "<h1",
        "<h2",
        "<h3",
        "<h4",
        "<h5",
        "<h6",
        "<p",
        "<div",
        "<br",
        "<ul",
        "<ol",
        "<li",
        "<strong",
        "<b>",
        "<em",
        "<i>",
        "<code",
        "<pre",
        "<a ",
        "<blockquote",
        "<del",
        "<s ",
        "<s>",
        "<hr",
        "<!--startfragment",
    ]
    .iter()
    .any(|tag| lower.contains(tag))
}

mod html;
use html::{decode_html_entities, extract_attr};

/// Convert common HTML clipboard fragments (headings, paragraphs, bold/italic/strike,
/// links, inline code, fenced code blocks, lists, blockquotes, horizontal rules) into Markdown.
pub fn convert_html_to_markdown(html: &str) -> String {
    // Keep structured samples intact when literal tags are part of source code.
    // The block editor can import this Markdown directly without flattening it.
    if (html.contains('`') || html.contains("~~~") || html.starts_with("    "))
        && html::contains_code_sample(html)
    {
        return html.to_owned();
    }
    let mut out = String::with_capacity(html.len());
    let mut in_pre = false;
    let mut in_code = false;
    let mut in_blockquote = false;
    let mut list_stack: Vec<(bool, usize)> = Vec::new(); // (ordered, counter)
    let mut link_href_stack: Vec<(usize, Option<String>)> = Vec::new();

    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Skip HTML comments
            if html[i..].starts_with("<!--") {
                if let Some(end) = html[i + 4..].find("-->") {
                    i += 4 + end + 3;
                    continue;
                }
            }
            if let Some(gt_rel) = html::tag_end(&html[i + 1..]) {
                let raw_tag = html[i + 1..i + 1 + gt_rel].trim();
                i += 1 + gt_rel + 1;
                if raw_tag.is_empty() {
                    continue;
                }
                let closing = raw_tag.starts_with('/');
                let body = if closing {
                    raw_tag[1..].trim()
                } else {
                    raw_tag
                };
                let body = body.trim_end_matches('/').trim();
                let mut parts = body.splitn(2, char::is_whitespace);
                let tag_name = parts.next().unwrap_or("").to_ascii_lowercase();
                let attrs = parts.next().unwrap_or("");

                match (closing, tag_name.as_str()) {
                    (false, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                        let level = tag_name.as_bytes()[1].saturating_sub(b'0') as usize;
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        if !out.is_empty() && !out.ends_with("\n\n") {
                            out.push('\n');
                        }
                        for _ in 0..level {
                            out.push('#');
                        }
                        out.push(' ');
                    }
                    (true, "h1" | "h2" | "h3" | "h4" | "h5" | "h6") => {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push('\n');
                    }
                    (false, "p" | "div") => {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    (true, "p" | "div") => {
                        if !out.ends_with("\n\n") {
                            if !out.ends_with('\n') {
                                out.push('\n');
                            }
                            if tag_name == "p" {
                                out.push('\n');
                            }
                        }
                    }
                    (false, "br") => out.push('\n'),
                    (false, "hr") => {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("---\n\n");
                    }
                    (false, "strong" | "b") => out.push_str("**"),
                    (true, "strong" | "b") => out.push_str("**"),
                    (false, "em" | "i") => out.push('*'),
                    (true, "em" | "i") => out.push('*'),
                    (false, "del" | "s" | "strike") => out.push_str("~~"),
                    (true, "del" | "s" | "strike") => out.push_str("~~"),
                    (false, "pre") => {
                        in_pre = true;
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("```\n");
                    }
                    (true, "pre") => {
                        in_pre = false;
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("```\n\n");
                    }
                    (false, "code") => {
                        in_code = true;
                        if !in_pre {
                            out.push('`');
                        }
                    }
                    (true, "code") => {
                        if !in_pre && in_code {
                            out.push('`');
                        }
                        in_code = false;
                    }
                    (false, "blockquote") => {
                        in_blockquote = true;
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push_str("> ");
                    }
                    (true, "blockquote") => {
                        in_blockquote = false;
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        out.push('\n');
                    }
                    (false, "ul") => {
                        list_stack.push((false, 0));
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    (false, "ol") => {
                        list_stack.push((true, 0));
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    (true, "ul" | "ol") => {
                        list_stack.pop();
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                        if list_stack.is_empty() {
                            out.push('\n');
                        }
                    }
                    (false, "li") => {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push('\n');
                        }
                        let depth = list_stack.len().saturating_sub(1);
                        for _ in 0..depth {
                            out.push_str("  ");
                        }
                        if let Some((ordered, counter)) = list_stack.last_mut() {
                            if *ordered {
                                *counter += 1;
                                out.push_str(&format!("{}. ", *counter));
                            } else {
                                out.push_str("- ");
                            }
                        } else {
                            out.push_str("- ");
                        }
                    }
                    (true, "li") => {
                        if !out.ends_with('\n') {
                            out.push('\n');
                        }
                    }
                    (false, "img") => {
                        if let Some(image) = html::image(attrs) {
                            out.push_str(&image);
                        }
                    }
                    (false, "a") => {
                        let href = extract_attr(attrs, "href").filter(|h| {
                            !h.is_empty()
                                && !h.contains(char::is_control)
                                && !h.trim().to_ascii_lowercase().starts_with("javascript:")
                        });
                        link_href_stack.push((out.len(), href));
                    }
                    (true, "a") => {
                        if let Some((start, Some(href))) = link_href_stack.pop() {
                            let body = out.split_off(start);
                            let label = body.trim();
                            if label.starts_with("<img ") && label.ends_with(" />") {
                                out.push_str(&format!(
                                    "<a href=\"{}\">{label}</a>",
                                    html::escape_attr(&href)
                                ));
                            } else if !label.is_empty() {
                                out.push_str(&format!("[{label}]({href})"));
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }
            // A literal or incomplete tag must advance past '<' even if no '>' follows.
            out.push('<');
            i += 1;
            continue;
        }
        let next_lt = html[i..].find('<').map_or(html.len(), |rel| i + rel);
        let text = decode_html_entities(&html[i..next_lt]);
        i = next_lt;
        if in_pre {
            out.push_str(&text);
        } else {
            let collapsed: String = text
                .split('\n')
                .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(if in_blockquote { "\n> " } else { " " });
            if !collapsed.is_empty() {
                let needs_space = text.starts_with(char::is_whitespace)
                    && !out.is_empty()
                    && !out.ends_with([' ', '\n', '(', '[', '*', '`', '~']);
                if needs_space {
                    out.push(' ');
                }
                out.push_str(&collapsed);
                if text.ends_with(char::is_whitespace) && !out.ends_with([' ', '\n']) {
                    out.push(' ');
                }
            }
        }
    }

    // Collapse >2 consecutive newlines and trim surrounding blank lines
    let mut normalized = String::with_capacity(out.len());
    let mut nl_run = 0;
    for ch in out.trim().chars() {
        if ch == '\n' {
            nl_run += 1;
            if nl_run <= 2 {
                normalized.push(ch);
            }
        } else {
            nl_run = 0;
            normalized.push(ch);
        }
    }
    normalized
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_headings_emphasis_links_lists_and_code() {
        let html = r#"<h1>Release Notes</h1><p>Visit <a href="https://netcatty.dev">Netcatty</a> for <strong>bold</strong>, <em>italic</em>, and <code>inline</code>.</p><ul><li>First</li><li>Second</li></ul><ol><li>One</li><li>Two</li></ol><pre><code>let x = 1 &lt; 2;</code></pre>"#;
        assert!(looks_like_html(html));
        let md = convert_html_to_markdown(html);
        assert!(md.contains("# Release Notes"), "{md}");
        assert!(md.contains("[Netcatty](https://netcatty.dev)"), "{md}");
        assert!(md.contains("**bold**"), "{md}");
        assert!(md.contains("*italic*"), "{md}");
        assert!(md.contains("`inline`"), "{md}");
        assert!(md.contains("- First\n- Second"), "{md}");
        assert!(md.contains("1. One\n2. Two"), "{md}");
        assert!(md.contains("```\nlet x = 1 < 2;\n```"), "{md}");
    }

    #[test]
    fn malformed_html_progress_and_one_pass_entities() {
        assert_eq!(convert_html_to_markdown("<p>5 < 9</p> <"), "5 < 9\n\n<");
        assert_eq!(
            convert_html_to_markdown("<p>&#x1f680; &amp;lt; &#20013; &#1114112;</p>"),
            "🚀 &lt; 中 &#1114112;"
        );
    }

    #[test]
    fn clipboard_html_examples_stay_literal() {
        for text in [
            "Use `<img src='public/x.png'>`",
            "~~~html\n<img src='public/a.png'>\n~~~",
            "    <img src='public/a.png'>",
        ] {
            assert_eq!(convert_html_to_markdown(text), text);
        }
    }

    #[test]
    fn clipboard_images_keep_dimensions_and_badges() {
        let screenshot = r#"<img data-src="ignore" width = "25%" height='20px' src="public/demo.png" alt="x > y">"#;
        assert!(looks_like_html(screenshot));
        assert_eq!(
            convert_html_to_markdown(screenshot),
            r#"<img src="/demo.png" alt="x &gt; y" width="25%" />"#
        );
        assert_eq!(
            convert_html_to_markdown(
                r#"<a href="https://example.com"><img alt="Release" src="//cdn.test/badge.png"></a>"#
            ),
            "[![Release](https://cdn.test/badge.png)](https://example.com)"
        );
        assert_eq!(
            convert_html_to_markdown(
                r#"<a href="/go"><img width="32" src="http://cdn.test/a.png"/></a>"#
            ),
            r#"<a href="/go"><img src="https://cdn.test/a.png" alt="" width="32" /></a>"#
        );
        assert_eq!(
            convert_html_to_markdown(r#"<img src="docs/a (1).png" alt="[A]">"#),
            "![A](<docs/a (1).png>)"
        );
        for invalid in [
            "javascript:alert(1)",
            "data:image/png;base64,abc",
            "file:///tmp/a",
            "javasc&#114;ipt:alert(1)",
        ] {
            assert_eq!(
                convert_html_to_markdown(&format!(r#"<p>keep</p><img src="{invalid}">"#)),
                "keep"
            );
        }
    }

    #[test]
    fn plain_text_is_not_detected_as_html() {
        assert!(!looks_like_html("hello world 1 < 2 and 3 > 1"));
    }
}
