//! Irreversible fallback for tool arguments and results sent to a model.
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;

const MASK: &str = "[REDACTED]";
static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
    (r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?(?:-----END [A-Z0-9 ]*PRIVATE KEY-----|$)",MASK),
    (r"(?i)\b(Bearer)\s+[A-Za-z0-9._~+/=-]{8,}","${1} [REDACTED]"),
    (r"(?i)([a-z][a-z0-9+.-]*://[^\s:/@]+:)[^\s@]+(@)","${1}[REDACTED]${2}"),
    (r#"(?is)(["']?[a-z0-9_.-]*(?:password|passwd|passphrase|pwd|token|secret|api[_-]?key|access[_-]?key|private[_-]?key|credential)[a-z0-9_.-]*["']?\s*[:=]\s*)(?:"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|[^\s"',;]+)"#,"${1}[REDACTED]"),
    (r#"(?i)(--(?:password|passwd|passphrase|pwd|token|secret|api-key|access-key|secret-key|private-key))\s+(?:"[^"]+"|'[^']+'|\S+)"#,"${1} [REDACTED]"),
    (r"\b(?:gh[pousr]_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9_-]{20,})\b",MASK),
].into_iter().map(|(p,r)|(Regex::new(p).unwrap(),r)).collect()
});
pub fn redact_text(text: &str) -> String {
    let mut out = std::borrow::Cow::Borrowed(text);
    for (pattern, replacement) in PATTERNS.iter() {
        if let std::borrow::Cow::Owned(value) = pattern.replace_all(&out, *replacement) {
            out = std::borrow::Cow::Owned(value);
        }
    }
    out.into_owned()
}
pub fn redact_value(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, field) in map {
                let key: String = key
                    .chars()
                    .filter(char::is_ascii_alphanumeric)
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                if [
                    "password",
                    "passwd",
                    "passphrase",
                    "pwd",
                    "token",
                    "secret",
                    "apikey",
                    "accesskey",
                    "secretkey",
                    "privatekey",
                    "credential",
                    "credentials",
                ]
                .iter()
                .any(|suffix| key.ends_with(suffix))
                {
                    *field = Value::String(MASK.into());
                } else {
                    redact_value(field);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(redact_value),
        Value::String(text) => *text = redact_text(text),
        _ => {}
    }
}
pub fn redact_result(text: &str) -> String {
    if let Ok(original @ (Value::Object(_) | Value::Array(_))) = serde_json::from_str::<Value>(text)
    {
        let mut safe = original.clone();
        redact_value(&mut safe);
        if safe == original {
            return text.into();
        }
        return safe.to_string();
    }
    redact_text(text)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserving_wire_text_masks_nested_keys_bearer_and_command_line() {
        let original = "{ \"nested\":[{\"label\":\"saved\"}] }";
        assert_eq!(redact_result(original), original);
        let value:Value=serde_json::from_str(&redact_result(r#"{"headers":{"token":"fixture"},"note":"Bearer test-fixture-token --password 'private value'"}"#)).unwrap();
        assert_eq!(value["headers"]["token"], MASK);
        assert_eq!(value["note"], "Bearer [REDACTED] --password [REDACTED]");
        assert_eq!(redact_text("pwd --pwd 'a b' end"), "pwd --pwd [REDACTED] end");
        assert_eq!(
            redact_text("https://test:fixture@example.invalid"),
            "https://test:[REDACTED]@example.invalid"
        );
    }
}
