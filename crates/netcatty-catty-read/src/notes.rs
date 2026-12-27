use netcatty_domain::models::Note;
use serde_json::{Value, json};

const MAX_CHARS: usize = 6000;

pub fn summary(note: &Note) -> Value {
    let mut row = json!({
        "id":note.id, "title":note.title, "updatedAt":note.updated_at,
        "contentLength":note.content.encode_utf16().count(),
    });
    if let Some(group) = &note.group {
        row["group"] = json!(group);
    }
    if let Some(tags) = &note.tags {
        row["tags"] = json!(tags);
    }
    if let Some(ids) = &note.linked_host_ids {
        row["linkedHostIds"] = json!(ids);
    }
    row
}

fn safe_integer(value: &Value, default: usize) -> Option<usize> {
    if value.is_null() {
        return Some(default);
    }
    let n = value.as_f64()?;
    (n >= 0. && n.fract() == 0. && n <= 9_007_199_254_740_991.).then_some(n as usize)
}

// The catalog uses JavaScript string offsets. Advance whole characters without
// allocating a second copy of the full note for each page.
fn bounded_prefix(s: &str, limit: usize) -> (&str, usize) {
    let mut units = 0;
    for (byte, c) in s.char_indices() {
        if units + c.len_utf16() > limit {
            return (&s[..byte], units);
        }
        units += c.len_utf16();
    }
    (s, units)
}

pub(super) fn read(note: &Note, args: &Value) -> Value {
    let error = |text| json!({"ok":false,"error":text});
    let text = note.content.as_str();
    let total = text.encode_utf16().count();
    let Some(offset) = safe_integer(&args["offset"], 0).filter(|&n| n <= total) else {
        return error("offset must be an integer within the note content.");
    };
    let Some(size) = safe_integer(&args["maxChars"], MAX_CHARS).filter(|&n| n >= 2) else {
        return error("maxChars must be an integer of at least 2 (capped at 6000).");
    };
    let query = match args.get("query") {
        None => None,
        Some(Value::String(q)) if q.is_empty() => None,
        Some(Value::String(q)) if q.encode_utf16().count() <= 200 => Some(q.as_str()),
        _ => return error("query must be a nonempty literal string of at most 200 characters."),
    };
    if args
        .get("expectedUpdatedAt")
        .is_some_and(|v| v.as_f64() != Some(note.updated_at as f64))
    {
        return error("The note changed. Restart reading from offset 0 without expectedUpdatedAt.");
    }
    let (prefix, actual_offset) = bounded_prefix(text, offset);
    if actual_offset != offset {
        return error("offset splits a Unicode character. Use the returned nextOffset.");
    }
    let rest = &text[prefix.len()..];
    let (start, rest, match_offset) = match query {
        None => (offset, rest, None),
        Some(q) => match rest.find(q) {
            Some(hit) => {
                let found = offset + rest[..hit].encode_utf16().count();
                (found, &rest[hit..], Some(found))
            }
            None => (total, "", None),
        },
    };
    let (excerpt, count) = bounded_prefix(rest, size.min(MAX_CHARS));
    let end = start + count;
    let next = if query.is_some() {
        rest.chars()
            .next()
            .map(|c| start + c.len_utf16())
            .filter(|n| *n < total)
    } else {
        (end < total).then_some(end)
    };
    let mut result = json!({
        "ok":true,"note":{"id":note.id,"title":note.title.chars().take(120).collect::<String>(),
            "content":excerpt,"createdAt":note.created_at,"updatedAt":note.updated_at},
        "offset":start,"endOffset":end,"totalChars":total,"nextOffset":next,"hasMore":next.is_some(),
    });
    if query.is_some() {
        result["matchOffset"] = json!(match_offset);
    }
    result
}

#[test]
fn note_pages_advance_one_scalar_for_overlapping_emoji() {
    let note: Note = serde_json::from_value(json!({
        "id":"one", "title":"test", "content":"中🐈🐈🐈", "createdAt":1, "updatedAt":2
    })).unwrap();
    let first = read(&note, &json!({"query":"🐈🐈", "maxChars":3}));
    assert_eq!(first["matchOffset"], 1);
    assert_eq!(first["note"]["content"], "🐈");
    assert_eq!(first["nextOffset"], 3);
    let next = read(&note, &json!({"query":"🐈🐈", "offset":first["nextOffset"]}));
    assert_eq!(next["matchOffset"], 3);
    assert_eq!(next["endOffset"], 7);
}

#[test]
fn note_pages_preserve_unicode_and_overlapping_searches() {
    let body = format!("{}🐈中文\n{}", "a".repeat(5999), "ababa");
    let note: Note = serde_json::from_value(
        json!({"id":"one","title":"notes","content":body,"createdAt":1,"updatedAt":2}),
    )
    .unwrap();
    let a = read(&note, &json!({"maxChars":1000000}));
    assert_eq!(a["nextOffset"], 5999);
    let b = read(
        &note,
        &json!({"offset":a["nextOffset"],"expectedUpdatedAt":2}),
    );
    assert_eq!(b["nextOffset"], Value::Null);
    assert_eq!(
        format!(
            "{}{}",
            a["note"]["content"].as_str().unwrap(),
            b["note"]["content"].as_str().unwrap()
        ),
        body
    );
    let hit = read(&note, &json!({"query":"aba","maxChars":4}));
    let next = read(&note, &json!({"query":"aba","offset":hit["nextOffset"]}));
    assert_eq!(hit["note"]["content"], "abab");
    assert_eq!(
        next["matchOffset"].as_u64(),
        hit["matchOffset"].as_u64().map(|n| n + 2)
    );
    let miss = read(&note, &json!({"query":"ABA"}));
    assert_eq!(miss["nextOffset"], Value::Null);
    assert_eq!(miss["matchOffset"], Value::Null);
    assert_eq!(miss["note"]["content"], "");
    for invalid in [
        json!({"offset":6000}),
        json!({"offset":-1}),
        json!({"offset":0.1}),
        json!({"offset":"1"}),
        json!({"maxChars":1}),
        json!({"query":null}),
        json!({"query":"🐈".repeat(101)}),
        json!({"expectedUpdatedAt":1}),
    ] {
        assert_eq!(read(&note, &invalid)["ok"], false, "{invalid}");
    }
}
