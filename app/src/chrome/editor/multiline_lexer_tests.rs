use super::*;
fn style(parser: &LexicalHighlighter, offset: usize) -> Option<&'static str> {
    let (open, close) = parser.block?;
    parser
        .multiline(&(offset..offset + 1), open, close)
        .into_iter()
        .find(|(range, _)| range.contains(&offset))
        .map(|(_, kind)| kind)
}

#[test]
fn swift_declarations_and_strings_have_distinct_styles() {
    let mut parser = LexicalHighlighter::new("swift").unwrap();
    let text = "let title = \"var\" // comment";
    parser.set_document(&Rope::from(text), 0);
    assert_eq!(style(&parser, 0), Some("keyword"));
    assert_eq!(style(&parser, text.find("var").unwrap()), Some("string"));
    assert_eq!(style(&parser, text.find("comment").unwrap()), Some("comment"));
}

#[test]
fn viewport_begins_inside_a_block_and_edits_invalidate_later_lines() {
    for lang in [
        "powershell",
        "fsharp",
        "dart",
        "swift",
        "xml",
        "scss",
        "less",
        "sass",
    ] {
        let mut parser = LexicalHighlighter::new(lang).unwrap();
        let (open, close) = parser.block.unwrap();
        let text = format!(
            "\"{open}\" 7\r\n{open}\r\n{}中文 23\r\n{close} 42",
            "\r\n".repeat(300)
        );
        parser.set_document(&Rope::from(text.as_str()), 0);
        let inner = text.find("23").unwrap();
        let end = text.find("42").unwrap();
        assert_eq!(style(&parser, inner), Some("comment"), "{lang}");
        assert_eq!(style(&parser, text.find('7').unwrap()), Some("number"));
        assert_eq!(style(&parser, end), Some("number"));
        let edited = text.replace(
            &format!("{open}\r\n"),
            &format!("{}\r\n", " ".repeat(open.len())),
        );
        parser.set_document(&Rope::from(edited.as_str()), 1);
        assert_eq!(style(&parser, inner), Some("number"));
    }
}

#[test]
fn powershell_here_strings_control_variable_expansion_and_ignore_comment_markers() {
    for quote in ["'", "\""] {
        let mut parser = LexicalHighlighter::new("powershell").unwrap();
        let text = format!("$x = @{quote}\n<# 12 $value `$literal\n{quote}@\nreturn");
        parser.set_document(&Rope::from(text.as_str()), 0);
        assert_eq!(style(&parser, text.find("12").unwrap()), Some("string"));
        assert_eq!(
            style(&parser, text.find("$literal").unwrap()),
            Some("string.escape")
        );
        assert_eq!(
            style(&parser, text.find("$value").unwrap()),
            Some(if quote == "'" { "string" } else { "variable" })
        );
        assert_eq!(
            style(&parser, text.find("return").unwrap()),
            Some("keyword")
        );
    }
}

#[test]
fn fsharp_multiplication_does_not_start_a_comment() {
    let mut parser = LexicalHighlighter::new("fsharp").unwrap();
    let text = "let multiply = (*)\nlet n = 3 (* end *) + 7";
    parser.set_document(&Rope::from(text), 0);
    assert_eq!(style(&parser, text.find('3').unwrap()), Some("number"));
    assert_eq!(style(&parser, text.find("end").unwrap()), Some("comment"));
    assert_eq!(style(&parser, text.find('7').unwrap()), Some("number"));
}

#[test]
fn xml_cdata_keeps_embedded_markup_literal_and_reenters_xml_after_terminator() {
    let mut parser = LexicalHighlighter::new("xml").unwrap();
    let text = format!(
        "<outer><![CDATA[\r\n{}<item id=\"3\"> &amp; <!-- 42\r\n中文 ]]><real id=\"7\"/>",
        "\n".repeat(260)
    );
    parser.set_document(&Rope::from(text.as_str()), 0);
    for token in ["<item", "id=", "\"3", "&amp;", "<!--", "42"] {
        assert_eq!(style(&parser, text.find(token).unwrap()), None, "{token}");
    }
    for token in ["<![CDATA[", "]]>"] {
        assert_eq!(
            style(&parser, text.find(token).unwrap()),
            Some("punctuation.delimiter")
        );
    }
    assert_eq!(
        style(&parser, text.find("<real").unwrap()),
        Some("variable")
    );
    let edited = text.replace("<![CDATA[", "         ");
    parser.set_document(&Rope::from(edited.as_str()), 0);
    assert_eq!(
        style(&parser, edited.find("<item").unwrap()),
        Some("variable")
    );
    assert_eq!(
        style(&parser, edited.find("<real").unwrap()),
        Some("comment")
    );
}

#[test]
fn inline_xml_cdata_does_not_mask_adjacent_comment_or_tag() {
    let text = "<![CDATA[foo]]><!--x--><![CDATA[<!--]]><end/>";
    let mut parser = LexicalHighlighter::new("xml").unwrap();
    parser.set_document(&Rope::from(text), 0);
    assert_eq!(style(&parser, text.find('x').unwrap()), Some("comment"));
    assert_eq!(style(&parser, text.rfind("<!--").unwrap()), None);
    assert_eq!(style(&parser, text.find("<end").unwrap()), Some("variable"));
}

#[test]
fn powershell_inline_interpolation_preserves_escape_and_quote_boundaries() {
    let mut parser = LexicalHighlighter::new("powershell").unwrap();
    let text = r#"Write-Output "Hello $name `$literal `" <# $other" # end
'$single' $after
"unfinished $next
return 42
$x = "路径 C:\"; $z = 2"#;
    parser.set_document(&Rope::from(text), 0);
    for name in ["$name", "$other", "$after", "$next", "$z"] {
        assert_eq!(
            style(&parser, text.find(name).unwrap()),
            Some("variable"),
            "{name}"
        );
    }
    for name in ["$literal", "`\""] {
        assert_eq!(
            style(&parser, text.find(name).unwrap()),
            Some("string.escape")
        );
    }
    for name in ["$single", "<#"] {
        assert_eq!(style(&parser, text.find(name).unwrap()), Some("string"));
    }
    assert_eq!(style(&parser, text.find("# end").unwrap()), Some("comment"));
    assert_eq!(
        style(&parser, text.find("return").unwrap()),
        Some("keyword")
    );
}
