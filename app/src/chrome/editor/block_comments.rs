//! Wrap a selection or unwrap the surrounding block in a single editor edit.
use std::ops::Range;

fn delimiters(language: &str) -> Option<(&'static str, &'static str)> {
    Some(match language {
        "c" | "cpp" | "csharp" | "css" | "dart" | "go" | "java" | "javascript" | "jsonc"
        | "json5" | "kotlin" | "less" | "php" | "rust" | "sass" | "scss" | "sql" | "swift" | "typescript"
        | "vb" => ("/*", "*/"),
        "html" | "markdown" | "xml" | "vue" | "svelte" => ("<!--", "-->"),
        "ruby" => ("=begin", "=end"),
        "python" => ("'''", "'''"),
        "fsharp" => ("(*", "*)"),
        "lua" => ("--[[", "]]"),
        "powershell" => ("<#", "#>"),
        _ => return None,
    })
}

// Search only the two boundary lines. Do not combine adjacent comments.
fn surrounding(text: &str, range: &Range<usize>, open: &str, close: &str) -> Option<Range<usize>> {
    let before = text[..range.start].rfind('\n').map_or(0, |n| n + 1);
    let after = text[range.end..]
        .find('\n')
        .map_or(text.len(), |n| range.end + n);
    let start = if text[range.start..].starts_with(open) {
        range.start
    } else {
        before + text[before..range.start].rfind(open)?
    };
    let end = if text[..range.end].ends_with(close) {
        range.end
    } else {
        range.end + text[range.end..after].find(close)? + close.len()
    };
    let body = text.get(start + open.len()..end.checked_sub(close.len())?)?;
    (!body.contains(close)).then_some(start..end)
}

/// The line command uses whole-line delimiters but tracks the original cursors.
pub(super) fn line_edits(
    text: &str,
    span: Range<usize>,
    language: &str,
) -> Option<[(Range<usize>, String); 2]> {
    let (open, close) = delimiters(language)?;
    let first_line = text[span.clone()]
        .split('\n')
        .next()?
        .trim_end_matches('\r');
    let start = span.start + first_line.len() - first_line.trim_start_matches([' ', '\t']).len();
    let end = span.end;
    if let Some(outer) = surrounding(text, &(start..end), open, close) {
        let inside = &text[outer.start + open.len()..outer.end - close.len()];
        let left = outer.start + open.len() + usize::from(inside.starts_with(' '));
        let right = outer.end - close.len() - usize::from(inside.ends_with(' '));
        return Some([
            (outer.start..left, String::new()),
            (right.max(left)..outer.end, String::new()),
        ]);
    }
    Some([
        (start..start, format!("{open} ")),
        (end..end, format!(" {close}")),
    ])
}

pub(super) fn edit(
    text: &str,
    range: Range<usize>,
    language: &str,
) -> Option<(Range<usize>, String, Range<usize>)> {
    let (open, close) = delimiters(language)?;
    if let Some(outer) = surrounding(text, &range, open, close) {
        let content = &text[outer.start + open.len()..outer.end - close.len()];
        let content = content.strip_prefix(' ').unwrap_or(content);
        let content = content.strip_suffix(' ').unwrap_or(content);
        let selection = outer.start..outer.start + content.len();
        return Some((outer, content.to_owned(), selection));
    }
    let start = range.start + open.len() + 1;
    let content = format!("{open} {} {close}", &text[range.clone()]);
    let selection = start..start + range.len();
    Some((range, content, selection))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn unwrap_only_the_local_block_and_select_its_unicode_body() {
        assert_eq!(delimiters("swift"), Some(("/*", "*/")));
        let text = "/* a */ 猫 /* 🐾 */";
        let start = text.find("🐾").unwrap();
        let (outer, value, selection) = edit(text, start..start, "rust").unwrap();
        assert_eq!(&text[outer.clone()], "/* 🐾 */");
        assert_eq!(value, "🐾");
        assert_eq!(selection, outer.start..outer.start + value.len());
        assert_eq!(
            edit(text, 0..text.len(), "rust").unwrap().1,
            format!("/* {text} */")
        );
        assert_eq!(
            edit("", 0..0, "html").unwrap(),
            (0..0, "<!--  -->".into(), 5..5)
        );
        assert!(edit("", 0..0, "plaintext").is_none());
    }
}
