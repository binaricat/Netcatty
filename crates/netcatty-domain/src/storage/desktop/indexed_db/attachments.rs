//! Match domain/aiSessionAttachmentSanitizer.ts on the native copy.
//! The renderer counts UTF-16 code units, including for plain data URLs.
use serde_json::Value;

const MAX_BYTES: usize = 20 << 20;

fn units(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}

fn estimate(s: &str) -> usize {
    let mut payload = s;
    if s.starts_with("data:") {
        if let Some(comma) = s.as_bytes().iter().take(3 * 256).position(|b| *b == b',') {
            let header = &s[..comma];
            if units(header) < 256 {
                payload = &s[comma + 1..];
                if !header.to_ascii_lowercase().ends_with(";base64") {
                    return units(payload);
                }
            }
        }
    }
    let padding = if payload.ends_with("==") {
        2
    } else {
        usize::from(payload.ends_with('='))
    };
    (units(payload) * 3 / 4).saturating_sub(padding)
}

pub(super) fn strip_oversized(session: &mut Value) {
    let Some(messages) = session.get_mut("messages").and_then(Value::as_array_mut) else {
        return;
    };
    for message in messages {
        for field in ["images", "attachments"] {
            let Some(items) = message.get_mut(field).and_then(Value::as_array_mut) else {
                continue;
            };
            for item in items.iter_mut().filter_map(Value::as_object_mut) {
                let large_preview = item
                    .get("previewText")
                    .and_then(Value::as_str)
                    .is_some_and(|s| s.len() > MAX_BYTES && units(s) > MAX_BYTES);
                if !large_preview
                    && !["base64Data", "dataUrl"].iter().any(|key| {
                        item.get(*key)
                            .and_then(Value::as_str)
                            .is_some_and(|s| s.len() > MAX_BYTES && estimate(s) > MAX_BYTES)
                    })
                {
                    continue;
                }
                item.remove("dataUrl");
                if large_preview {
                    item.remove("previewText");
                }
                item.insert("base64Data".into(), "".into());
                item.insert("contentUnavailable".into(), true.into());
            }
        }
    }
}

#[cfg(test)]
#[test]
fn estimated_sizes_match_electron_base64_and_data_url_rules() {
    for (text, size) in [
        ("YQ==", 1),
        ("YWI=", 2),
        ("data:image/png;BASE64,YWJj", 3),
        ("data:text/plain,猫🐈", 3),
        ("data:,", 0),
    ] {
        assert_eq!(estimate(text), size);
    }
}
