//! Vault previews follow Electron's domain/snippetPreview.ts. The editable,
//! searchable and executable command remains the original string.
fn whitespace(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

pub(super) fn summary(code: &str) -> String {
    // Only a single ellipsized card line is visible. Avoid allocating or
    // shaping an entire automation script for every offscreen row.
    let mut out = String::new();
    let mut space = false;
    for c in code.chars() {
        if whitespace(c) {
            space = !out.is_empty();
            continue;
        }
        if out.len() >= 1024 {
            out.push('…');
            break;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    out
}

pub(crate) fn tooltip(code: &str) -> String {
    let mut out = String::new();
    let mut chars = code.trim_end_matches(whitespace).chars().peekable();
    let (mut units, mut lines) = (0, 1);
    while let Some(mut c) = chars.next() {
        if c == '\r' && chars.peek() == Some(&'\n') {
            c = chars.next().unwrap();
        }
        if c == '\n' {
            lines += 1;
        }
        units += c.len_utf16();
        if lines > 8 || units > 280 {
            if units > 280 && lines <= 8 {
                out.truncate(out.trim_end_matches(whitespace).len());
            }
            if !out.ends_with('…') {
                out.push('…');
            }
            break;
        }
        out.push(c);
    }
    out
}

#[test]
fn compact_and_multiline_previews_follow_electron_limits() {
    let text = "\u{feff}   echo\t  abc\r\n   printf  中文   ";
    assert_eq!(summary(text), "echo abc printf 中文");
    assert_eq!(tooltip(text), "\u{feff}   echo\t  abc\n   printf  中文");
    assert_eq!(tooltip(" \r\n\t"), "");
    assert_eq!(
        tooltip("1\n2\n3\n4\n5\n6\n7\n8\n9"),
        "1\n2\n3\n4\n5\n6\n7\n8…"
    );
    assert_eq!(
        tooltip(&format!("{}🔑", "a".repeat(279))),
        format!("{}…", "a".repeat(279))
    );
    assert_eq!(
        tooltip(&format!("{}…more", "a".repeat(279))),
        format!("{}…", "a".repeat(279))
    );
    assert_eq!(tooltip(&"a".repeat(280)), "a".repeat(280));
    let large = "中".repeat(500_000);
    assert!(summary(&large).len() < 1032);
    assert_eq!(tooltip(&large).chars().count(), 281);
}
