//! JSON formatting uses source lexemes instead of a Value round trip. Duplicate
//! keys, object order, escapes, arbitrary precision numbers and CRLF survive.
use std::ops::Range;
type Issue = (Range<usize>, String);
fn issue(src: &str, at: usize, msg: &str) -> Issue {
    let len = src[at..].chars().next().map_or(0, char::len_utf8);
    (at..at + len, msg.to_owned())
}

fn lexemes(src: &str, comments: bool) -> Result<Vec<Range<usize>>, Issue> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let first = bytes[i];
        i += 1;
        match first {
            b' ' | b'\r' | b'\t' | b'\n' => continue,
            b'"' => {
                while i < bytes.len() {
                    match bytes[i] {
                        b'\\' => i = (i + 2).min(bytes.len()),
                        b'"' => {
                            i += 1;
                            break;
                        }
                        _ => i += 1,
                    }
                }
            }
            b'/' if comments && bytes.get(i) == Some(&b'/') => {
                i += src[i..].find(['\n', '\r']).unwrap_or(bytes.len() - i);
            }
            b'/' if comments && bytes.get(i) == Some(&b'*') => {
                let Some(end) = src[i + 1..].find("*/") else {
                    return Err(issue(src, start, "Unterminated comment"));
                };
                i += end + 3;
            }
            b'{' | b'}' | b'[' | b']' | b',' | b':' => {}
            _ => {
                while i < bytes.len()
                    && !matches!(
                        bytes[i],
                        b' ' | b'\r'
                            | b'\n'
                            | b'\t'
                            | b'{'
                            | b'}'
                            | b'['
                            | b']'
                            | b','
                            | b':'
                            | b'/'
                            | b'"'
                    )
                {
                    i += 1
                }
            }
        }
        out.push(start..i);
    }
    Ok(out)
}

fn validate(src: &str, tokens: &[Range<usize>], comments: bool) -> Result<(), Issue> {
    let mut buf = src.as_bytes().to_vec();
    let mut after = None;
    let mut trailing = false;
    for r in tokens.iter().rev() {
        let first = buf[r.start];
        if comments
            && (first == b'/' && matches!(buf.get(r.start + 1), Some(b'*' | b'/'))
                || first == b',' && matches!(after, Some(b'}' | b']')))
        {
            if first == b',' {
                after = Some(first);
                trailing = true;
            }
            for b in &mut buf[r.clone()] {
                if !matches!(*b, b'\n' | b'\r') {
                    *b = b' ';
                }
            }
        } else {
            if trailing && matches!(first, b'[' | b'{' | b',') {
                return Err(issue(src, r.start, "Unexpected comma"));
            }
            trailing = false;
            after = Some(first);
        }
    }
    serde_json::from_slice::<serde::de::IgnoredAny>(&buf).map_err(|e| {
        let start = src
            .split_inclusive('\n')
            .take(e.line().saturating_sub(1))
            .map(str::len)
            .sum::<usize>();
        let mut at = (start + e.column().saturating_sub(1)).min(src.len());
        while !src.is_char_boundary(at) {
            at -= 1;
        }
        issue(src, at, &e.to_string())
    })?;
    Ok(())
}

pub(super) fn check(src: &str, comments: bool) -> Result<(), Issue> {
    let tokens = lexemes(src, comments)?;
    validate(src, &tokens, comments)
}

pub(super) fn format(src: &str, comments: bool) -> Option<String> {
    if src.len() > 256 * 1024 {
        return None;
    }
    let tokens = lexemes(src, comments).ok()?;
    validate(src, &tokens, comments).ok()?;
    let nl = if src.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = String::new();
    let mut previous = "";
    let mut depth = 0usize;
    for r in &tokens {
        let value = &src[r.clone()];
        let close = matches!(value, "]" | "}");
        if close {
            depth = depth.checked_sub(1)?;
        }
        let open = matches!(previous, "[" | "{");
        if previous == "," || previous.starts_with('/') || (open != close) {
            out.push_str(nl);
            out.push_str(&"  ".repeat(depth));
        } else if previous == ":" || (value.starts_with('/') && !previous.is_empty()) {
            out.push(' ');
        }
        out.push_str(value);
        if matches!(value, "[" | "{") {
            depth += 1;
        }
        if out.len() > 1024 * 1024 || depth > 128 {
            return None;
        }
        previous = value;
    }
    if src.ends_with('\n') {
        out.push_str(nl);
    }
    if out == src {
        return None;
    }
    check(&out, comments).ok()?;
    Some(out)
}

#[test]
fn json_layout_preserves_lexemes() {
    let src = r#"{"z":1e+07,"z":9007199254740993,"a":["中文","\u0000",{}]}"#;
    let result = format(src, false).unwrap();
    assert_eq!(result,"{\n  \"z\": 1e+07,\n  \"z\": 9007199254740993,\n  \"a\": [\n    \"中文\",\n    \"\\u0000\",\n    {}\n  ]\n}");
    assert!(format(&result, false).is_none());
    assert!(check("[,]", true).is_err());
    assert!(check("[1,,]", true).is_err());
    let jsonc = "{\r\n// 中国\r\n\"url\":\"http://localhost/\",/*note*/}";
    assert!(check(jsonc, false).is_err());
    let result = format(jsonc, true).unwrap();
    assert!(result.contains("// 中国\r\n") && result.contains("/*note*/"));
    assert!(format("{\"invalid\":]", false).is_none());
    assert!(check("{\"名\":false,/*", true).is_err());
}
