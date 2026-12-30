//! Conservative JavaScript layout. Reuse the draft grammar, retain line breaks
//! and literal contents, and reject any edit that changes the parsed structure.
use tree_sitter::{Node, Parser};
#[derive(Clone, Copy)]
struct Token<'a> {
    node: Node<'a>,
    block: bool,
    operator: bool,
}
fn collect<'a>(n: Node<'a>, out: &mut Vec<Token<'a>>, depth: u16) -> Option<()> {
    if depth > 96 || out.len() > 32000 {
        return None;
    }
    if n.child_count() == 0
        || matches!(
            n.kind(),
            "regex"
                | "template_string"
                | "string"
                | "comment"
                | "jsx_element"
                | "jsx_self_closing_element"
        )
    {
        let parent = n.parent()?;
        out.push(Token {
            node: n,
            block: matches!(
                parent.kind(),
                "statement_block" | "class_body" | "switch_body"
            ),
            operator: parent.child_by_field_name("operator") == Some(n)
                && parent.kind() == "binary_expression",
        });
    } else {
        let mut c = n.walk();
        for child in n.children(&mut c) {
            collect(child, out, depth + 1)?;
        }
    }
    Some(())
}
pub(crate) fn format_script(src: &str) -> Option<String> {
    format_with(src, &tree_sitter_javascript::LANGUAGE.into())
}
pub(super) fn format_with(src: &str, language: &tree_sitter::Language) -> Option<String> {
    if src.len() > 256 * 1024 {
        return None;
    }
    let mut parser = Parser::new();
    parser.set_language(language).ok()?;
    let tree = parser.parse(src, None)?;
    if tree.root_node().has_error() {
        return None;
    }
    let mut tokens = vec![];
    collect(tree.root_node(), &mut tokens, 0)?;
    let mut result = String::new();
    let mut previous: Option<Token> = None;
    let mut indent = 0usize;
    let newline = if src.contains("\r\n") { "\r\n" } else { "\n" };
    for t in tokens {
        let text = &src[t.node.byte_range()];
        let close = matches!(text, "}" | "]" | ")");
        if close {
            indent = indent.saturating_sub(1);
        }
        if let Some(p) = previous {
            let last = &src[p.node.byte_range()];
            let gap = &src[p.node.end_byte()..t.node.start_byte()];
            let lines = gap.bytes().filter(|&b| b == b'\n').count();
            let wrap = (p.block && last == "{" && text != "}")
                || (t.block && text == "}" && last != "{")
                || (last == ";"
                    && p.node.parent()?.kind() != "for_statement"
                    && t.node.kind() != "comment");
            if lines > 0 || wrap {
                for _ in 0..lines.max(1) {
                    result.push_str(newline);
                }
                result.push_str(&"  ".repeat(indent));
            } else if !gap.is_empty()
                || t.operator
                || p.operator
                || matches!(
                    last,
                    "," | ":"
                        | "="
                        | "=>"
                        | "if"
                        | "for"
                        | "while"
                        | "switch"
                        | "catch"
                        | "return"
                        | "throw"
                )
                || matches!(text, "=" | "=>" | "else" | "catch" | "finally")
                || (text == "{" && t.block)
            {
                result.push(' ');
            }
        }
        result.push_str(text);
        if matches!(text, "{" | "[" | "(") {
            indent += 1;
        }
        previous = Some(t);
    }
    if src.ends_with('\n') {
        result.push_str(newline);
    }
    if result == src || result.len() > 1024 * 1024 {
        return None;
    }
    let check = parser.parse(&result, None)?;
    (check.root_node().to_sexp() == tree.root_node().to_sexp()).then_some(result)
}

#[test]
fn formatting_is_idempotent_preserves_literals_and_asi() {
    let input = "if(x){const y=1+2;log(`a   b`,/a  +/);}\nreturn\nvalue";
    let s = format_script(input).unwrap();
    assert_eq!(
        s,
        "if (x) {\n  const y = 1 + 2;\n  log(`a   b`, /a  +/);\n}\nreturn\nvalue"
    );
    assert!(format_script(&s).is_none());
    assert!(format_script("if (x {").is_none());
}
