use super::{normalize_note_heading_text, NoteHeadingItem};
use markdown::{mdast::Node, to_mdast, ParseOptions};

// mdast-util-to-string includes image alt text. markdown-rs normally omits it.
fn heading_text(node: &Node, out: &mut String) {
    match node {
        Node::Image(image) => out.push_str(&image.alt),
        Node::ImageReference(image) => out.push_str(&image.alt),
        _ => match node.children() {
            Some(children) => {
                for child in children {
                    heading_text(child, out);
                }
            }
            None => out.push_str(&node.to_string()),
        },
    }
}

fn slug(text: &str) -> String {
    let mut slug = String::with_capacity(text.len());
    for ch in text.chars().flat_map(char::to_lowercase) {
        if ch.is_ascii_alphanumeric() || ('\u{4e00}'..='\u{9fa5}').contains(&ch) {
            slug.push(ch);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug
}

/// Match domain/notes.ts's CommonMark + strikethrough tree, including headings
/// in lists and quotes. The source editor addresses lines starting at one.
pub fn extract_note_headings(markdown: &str) -> Vec<NoteHeadingItem> {
    let mut options = ParseOptions::default();
    options.constructs.gfm_strikethrough = true;
    let Ok(root) = to_mdast(markdown, &options) else {
        return Vec::new();
    };
    let mut headings = Vec::new();
    let mut pending = vec![&root];
    while let Some(node) = pending.pop() {
        if let Node::Heading(heading) = node {
            let mut text = String::new();
            heading_text(node, &mut text);
            let text = normalize_note_heading_text(&text);
            if !text.is_empty() {
                let line = heading.position.as_ref().map_or(1, |pos| pos.start.line);
                headings.push(NoteHeadingItem {
                    id: format!("heading-{}-{}", line - 1, slug(&text)),
                    level: heading.depth,
                    text,
                    line,
                });
            }
        } else if let Some(children) = node.children() {
            pending.extend(children.iter().rev());
        }
    }
    headings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_outline_tracks_setext_and_nested_headings_by_first_source_line() {
        let md = "部署 **文档**\n===\n\n> ## ~~Prod~~ &amp; [Ops](url)\n\n- ### ![db](x) `a*b`\n\nFirst\nsecond\n---";
        let headings = extract_note_headings(md);
        assert_eq!(
            headings
                .iter()
                .map(|h| (h.id.as_str(), h.level, h.text.as_str(), h.line))
                .collect::<Vec<_>>(),
            [
                ("heading-0-部署-文档", 1, "部署 文档", 1),
                ("heading-3-prod-ops", 2, "Prod & Ops", 4),
                ("heading-5-db-a-b", 3, "db a*b", 6),
                ("heading-7-first-second", 2, "First second", 8),
            ]
        );
    }

    #[test]
    fn notes_outline_collapses_ecmascript_whitespace_and_skips_bom_only_headings() {
        let headings = extract_note_headings("## \u{feff}Ops\u{feff}中文\u{feff}\n# \u{feff}\n# Named");
        assert_eq!(headings.len(), 2);
        assert_eq!(headings[0].text, "Ops 中文");
        assert_eq!(headings[0].id, "heading-0-ops-中文");
        assert_eq!(headings[1].id, "heading-2-named");
        let headings = extract_note_headings("## Before\u{85}After\n# A\u{a0}B");
        assert_eq!(headings[0].text, "Before\u{85}After");
        assert_eq!(headings[1].text, "A B");
    }

    #[test]
    fn notes_outline_excludes_indented_long_and_unclosed_code_fences() {
        let md = "    # indented\n\n````sh\n```\n# shell comment\n````\n# Actual ###\n\n~~~~\n~~~\n### hidden";
        let headings = extract_note_headings(md);
        assert_eq!(headings.len(), 1);
        assert_eq!(headings[0].id, "heading-6-actual");
        let headings = extract_note_headings("# Before\n```\n# not closed");
        assert_eq!(headings.len(), 1);
        assert_eq!(headings[0].id, "heading-0-before");
    }
}
