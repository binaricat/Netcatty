//! Analyze only JavaScript and TypeScript inside HTML script bodies. Parse each
//! body in original coordinates so navigation and diagnostics preserve UTF-8 offsets.
use super::*;
fn script_language(tag: Node, src: &str) -> Option<&'static str> {
    let mut lang = "javascript";
    let mut cursor = tag.walk();
    for attr in tag
        .named_children(&mut cursor)
        .filter(|n| n.kind() == "attribute")
    {
        let Some(name) = attr.named_child(0) else {
            continue;
        };
        let name = &src[name.byte_range()];
        if name.eq_ignore_ascii_case("src") {
            return None;
        }
        if name.eq_ignore_ascii_case("type") || name.eq_ignore_ascii_case("lang") {
            let value = attr
                .named_child(1)
                .map(|n| src[n.byte_range()].trim_matches(['\'', '"']).trim())
                .unwrap_or("");
            let value = value.to_ascii_lowercase();
            match (name.eq_ignore_ascii_case("lang"), value.as_str()) {
                (true, "ts" | "typescript")
                | (false, "text/typescript" | "application/typescript") => lang = "typescript",
                (true, "" | "js" | "javascript" | "jsx")
                | (
                    false,
                    ""
                    | "module"
                    | "text/javascript"
                    | "application/javascript"
                    | "text/ecmascript"
                    | "application/ecmascript",
                ) => {}
                _ => return None,
            }
        }
    }
    Some(lang)
}

impl Analysis {
    pub(in super::super) fn html(src: &str, language: &tree_sitter::Language) -> Self {
        let mut out = Self {
            document: true,
            ..Self::default()
        };
        let mut parser = Parser::new();
        if parser.set_language(language).is_err() {
            return out;
        }
        let Some(tree) = parser.parse(src, None) else {
            return out;
        };
        let mut walk = tree.walk();
        let mut count = 0;
        let mut prev = 0;
        let mut active = None;
        loop {
            let n = walk.node();
            let language = (n.kind() == "script_element")
                .then(|| n.named_child(0).and_then(|tag| script_language(tag, src)))
                .flatten();
            if let Some(lang) = language {
                if active != Some(lang) {
                    if let Some(grammar) = super::super::grammar(lang) {
                        active = parser.set_language(&grammar).ok().map(|_| lang);
                    } else {
                        active = None;
                    }
                }
                let mut c = n.walk();
                let body = n.named_children(&mut c).find(|c| c.kind() == "raw_text");
                if let Some(body) = body.filter(|b| !b.byte_range().is_empty()) {
                    if active == Some(lang) && parser.set_included_ranges(&[body.range()]).is_ok() {
                        if let Some(js) = parser.parse(src, None) {
                            out.ignored.push(prev..body.start_byte());
                            out.visit_program(js.root_node(), src);
                            prev = body.end_byte();
                            count += 1;
                            if count == 128 {
                                break;
                            }
                        }
                    }
                }
            }
            if walk.goto_first_child() {
                continue;
            }
            while !walk.goto_next_sibling() {
                if !walk.goto_parent() {
                    out.ignored.push(prev..src.len());
                    return out;
                }
            }
        }
        out.ignored.push(prev..src.len());
        out
    }
}
