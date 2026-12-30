//! Payload, result, snapshot, and lifecycle event validation for the 9 browser-allowed
//! Terminal Providers matching Electron `terminalProviderService.cjs`.

use std::collections::HashMap;

use serde_json::{json, Value};

use super::{
    TerminalProviderKind, DEFAULT_PROVIDER_DEADLINE_MS, MAX_PROVIDER_DEADLINE_MS,
    MAX_PROVIDER_JSON_BYTES, TERMINAL_THEME_COLOR_KEYS,
};
use crate::plugin_host::package::invalid;
use crate::types::TransportError;

const MAX_MATCHER_LINES: usize = 32;
const MAX_MATCHER_LINE_CHARS: usize = 96 * 1024;

const TERMINAL_EVENT_TYPES: &[&str] = &[
    "snapshot",
    "created",
    "connected",
    "reconnected",
    "cwdChanged",
    "titleChanged",
    "resized",
    "alternateScreenChanged",
    "commandSubmitted",
    "commandCompleted",
    "disconnected",
    "disposed",
];

const TERMINAL_STATUSES: &[&str] = &["connecting", "connected", "disconnected"];
const TERMINAL_SHELL_TYPES: &[&str] = &["posix", "fish", "powershell", "cmd", "unknown"];

pub fn normalize_deadline_ms(value: Option<u64>) -> Result<u64, TransportError> {
    let ms = value.unwrap_or(DEFAULT_PROVIDER_DEADLINE_MS);
    if !(1..=MAX_PROVIDER_DEADLINE_MS).contains(&ms) {
        return Err(invalid("Terminal Provider deadline is invalid"));
    }
    Ok(ms)
}

pub fn assert_bounded_json(value: &Value, label: &str) -> Result<(), TransportError> {
    let encoded = serde_json::to_vec(value)
        .map_err(|e| invalid(format!("{label} must be valid JSON: {e}")))?;
    if encoded.len() > MAX_PROVIDER_JSON_BYTES {
        return Err(invalid(format!(
            "{label} exceeds {} byte JSON limit",
            MAX_PROVIDER_JSON_BYTES
        )));
    }
    Ok(())
}

fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

pub fn assert_bounded_string<'a>(
    value: &'a Value,
    label: &str,
    max_len: usize,
) -> Result<&'a str, TransportError> {
    let s = value
        .as_str()
        .ok_or_else(|| invalid(format!("{label} is invalid")))?;
    let len = utf16_len(s);
    if len < 1 || len > max_len || s.contains('\0') {
        return Err(invalid(format!("{label} is invalid")));
    }
    Ok(s)
}

/// Rejects ASCII/C1 control characters and Unicode bidi override/isolate controls
/// matching Electron `assertVisibleString` (`terminalProviderService.cjs:192-204`).
pub fn assert_visible_string<'a>(
    value: &'a Value,
    label: &str,
    max_len: usize,
) -> Result<&'a str, TransportError> {
    let s = assert_bounded_string(value, label, max_len)?;
    for ch in s.chars() {
        let cp = ch as u32;
        if cp <= 0x1f
            || (0x7f..=0x9f).contains(&cp)
            || (0x202a..=0x202e).contains(&cp)
            || (0x2066..=0x2069).contains(&cp)
        {
            return Err(invalid(format!(
                "{label} contains unsafe control characters"
            )));
        }
    }
    Ok(s)
}

pub fn is_valid_hex_color(raw: &str) -> bool {
    let Some(hex) = raw.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

fn assert_optional_color(value: Option<&Value>, label: &str) -> Result<(), TransportError> {
    let Some(v) = value else {
        return Ok(());
    };
    if v.is_null() {
        return Ok(());
    }
    let color = assert_visible_string(v, label, 9)?;
    if !is_valid_hex_color(color) {
        return Err(invalid(format!("{label} is invalid")));
    }
    Ok(())
}

fn assert_annotations(value: &Value, label: &str) -> Result<(), TransportError> {
    let items = value
        .as_array()
        .filter(|a| a.len() <= 8)
        .ok_or_else(|| invalid(format!("{label} is invalid")))?;
    for item in items {
        let obj = item
            .as_object()
            .ok_or_else(|| invalid(format!("{label} item must be an object")))?;
        assert_visible_string(
            obj.get("text").unwrap_or(&Value::Null),
            &format!("{label} text"),
            512,
        )?;
        assert_optional_color(obj.get("color"), &format!("{label} color"))?;
    }
    Ok(())
}

fn valid_terminal_protocol(protocol: &str) -> bool {
    let mut bytes = protocol.bytes();
    let Some(first) = bytes.next() else {
        return false;
    };
    protocol.len() <= 256
        && first.is_ascii_alphanumeric()
        && bytes.all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

pub fn normalize_terminal_session_snapshot(value: &Value) -> Result<Value, TransportError> {
    let obj = value
        .as_object()
        .ok_or_else(|| invalid("Terminal session snapshot must be an object"))?;
    let protocol = obj
        .get("protocol")
        .and_then(Value::as_str)
        .filter(|p| valid_terminal_protocol(p))
        .ok_or_else(|| invalid("Terminal session protocol is invalid"))?;
    let status = obj
        .get("status")
        .and_then(Value::as_str)
        .filter(|s| TERMINAL_STATUSES.contains(s))
        .ok_or_else(|| invalid("Terminal session status is invalid"))?;
    let session_id = assert_bounded_string(
        obj.get("sessionId").unwrap_or(&Value::Null),
        "Terminal session ID",
        256,
    )?;

    let mut out = serde_json::Map::new();
    out.insert("sessionId".into(), json!(session_id));
    if let Some(v) = obj.get("hostId").filter(|v| !v.is_null()) {
        out.insert(
            "hostId".into(),
            json!(assert_bounded_string(v, "Terminal host ID", 512)?),
        );
    }
    if let Some(v) = obj.get("workspaceId").filter(|v| !v.is_null()) {
        out.insert(
            "workspaceId".into(),
            json!(assert_bounded_string(v, "Terminal workspace ID", 512)?),
        );
    }
    out.insert("protocol".into(), json!(protocol));
    out.insert("status".into(), json!(status));
    if let Some(v) = obj.get("cwd").filter(|v| !v.is_null()) {
        out.insert(
            "cwd".into(),
            json!(assert_bounded_string(v, "Terminal working directory", 4_096)?),
        );
    }
    if let Some(v) = obj.get("title").filter(|v| !v.is_null()) {
        out.insert(
            "title".into(),
            json!(assert_bounded_string(v, "Terminal title", 1_024)?),
        );
    }
    if let Some(v) = obj.get("shellType").filter(|v| !v.is_null()) {
        let shell = v
            .as_str()
            .filter(|s| TERMINAL_SHELL_TYPES.contains(s))
            .ok_or_else(|| invalid("Terminal session shell type is invalid"))?;
        out.insert("shellType".into(), json!(shell));
    }
    for (field, label) in [("cols", "column count"), ("rows", "row count")] {
        if let Some(v) = obj.get(field).filter(|v| !v.is_null()) {
            let dim = v
                .as_u64()
                .filter(|d| (1..=16_384).contains(d))
                .ok_or_else(|| invalid(format!("Terminal session {label} is invalid")))?;
            out.insert(field.into(), json!(dim));
        }
    }
    if let Some(v) = obj.get("alternateScreen").filter(|v| !v.is_null()) {
        let alt = v
            .as_bool()
            .ok_or_else(|| invalid("Terminal alternate-screen state is invalid"))?;
        out.insert("alternateScreen".into(), json!(alt));
    }
    let snapshot = Value::Object(out);
    assert_bounded_json(&snapshot, "Terminal session snapshot")?;
    Ok(snapshot)
}

pub fn normalize_terminal_session_event(value: &Value) -> Result<Value, TransportError> {
    let obj = value
        .as_object()
        .ok_or_else(|| invalid("Terminal session event is invalid"))?;
    let event_type = obj
        .get("type")
        .and_then(Value::as_str)
        .filter(|t| TERMINAL_EVENT_TYPES.contains(t))
        .ok_or_else(|| invalid("Terminal session event is invalid"))?;
    let session = normalize_terminal_session_snapshot(obj.get("session").unwrap_or(&Value::Null))?;
    let mut out = serde_json::Map::new();
    out.insert("type".into(), json!(event_type));
    out.insert("session".into(), session);
    if let Some(v) = obj.get("exitCode").filter(|v| !v.is_null()) {
        let code = v
            .as_i64()
            .filter(|c| c.unsigned_abs() <= (1u64 << 53) - 1)
            .ok_or_else(|| invalid("Terminal session exit code is invalid"))?;
        out.insert("exitCode".into(), json!(code));
    }
    let event = Value::Object(out);
    assert_bounded_json(&event, "Terminal session event")?;
    Ok(event)
}

fn validate_matcher_lines(payload: &Value) -> Result<HashMap<String, usize>, TransportError> {
    let lines = payload
        .get("lines")
        .and_then(Value::as_array)
        .filter(|a| (1..=MAX_MATCHER_LINES).contains(&a.len()))
        .ok_or_else(|| invalid("Terminal matcher payload lines are invalid"))?;
    let mut map = HashMap::with_capacity(lines.len());
    let mut total_chars = 0usize;
    for candidate in lines {
        let item = candidate
            .as_object()
            .ok_or_else(|| invalid("Terminal matcher payload line must be an object"))?;
        let line_id = assert_visible_string(
            item.get("lineId").unwrap_or(&Value::Null),
            "Terminal matcher line ID",
            64,
        )?;
        let line = assert_visible_string(
            item.get("line").unwrap_or(&Value::Null),
            "Terminal matcher line",
            8_192,
        )?;
        let line_u16 = utf16_len(line);
        total_chars += line_u16;
        if total_chars > MAX_MATCHER_LINE_CHARS {
            return Err(invalid("Terminal matcher payload exceeds its line budget"));
        }
        if map.contains_key(line_id) {
            return Err(invalid("Terminal matcher line IDs must be unique"));
        }
        if !item
            .get("bufferLineNumber")
            .and_then(Value::as_u64)
            .is_some_and(|n| n >= 1)
        {
            return Err(invalid("Terminal matcher buffer line number is invalid"));
        }
        map.insert(line_id.to_owned(), line_u16);
    }
    Ok(map)
}

pub fn validate_provider_payload(
    kind: TerminalProviderKind,
    operation: &str,
    payload: &Value,
) -> Result<(), TransportError> {
    if kind.operation() != operation {
        return Err(invalid("Terminal Provider operation does not match its kind"));
    }
    assert_bounded_json(payload, "Terminal Provider payload")?;
    match kind {
        TerminalProviderKind::Completion => {
            let input = assert_visible_string(
                payload.get("input").unwrap_or(&Value::Null),
                "Terminal completion input",
                4_096,
            )?;
            let cursor = payload
                .get("cursor")
                .and_then(Value::as_u64)
                .ok_or_else(|| invalid("Terminal completion cursor is invalid"))?;
            if cursor as usize > utf16_len(input) {
                return Err(invalid("Terminal completion cursor is invalid"));
            }
            if !matches!(
                payload.get("hostOs").and_then(Value::as_str),
                Some("linux" | "windows" | "macos")
            ) {
                return Err(invalid("Terminal completion host OS is invalid"));
            }
            if let Some(cwd_src) = payload.get("cwdSource").filter(|v| !v.is_null()) {
                if !matches!(cwd_src.as_str(), Some("prompt" | "fallback" | "none")) {
                    return Err(invalid("Terminal completion CWD source is invalid"));
                }
            }
            if !payload
                .get("maximum")
                .and_then(Value::as_u64)
                .is_some_and(|m| (1..=100).contains(&m))
            {
                return Err(invalid("Terminal completion maximum is invalid"));
            }
        }
        TerminalProviderKind::Decoration => {
            assert_visible_string(
                payload.get("reason").unwrap_or(&Value::Null),
                "Terminal decoration reason",
                128,
            )?;
        }
        TerminalProviderKind::Link | TerminalProviderKind::Hover => {
            assert_visible_string(
                payload.get("line").unwrap_or(&Value::Null),
                "Terminal Provider line",
                8_192,
            )?;
            if !payload
                .get("bufferLineNumber")
                .and_then(Value::as_u64)
                .is_some_and(|n| n >= 1)
            {
                return Err(invalid("Terminal Provider buffer line number is invalid"));
            }
        }
        TerminalProviderKind::Matcher => {
            validate_matcher_lines(payload)?;
        }
        TerminalProviderKind::Semantic => {
            assert_visible_string(
                payload.get("command").unwrap_or(&Value::Null),
                "Terminal semantic command",
                4_096,
            )?;
        }
        TerminalProviderKind::Prompt => {
            if payload.get("reason").and_then(Value::as_str) != Some("commandCompleted") {
                return Err(invalid("Terminal prompt reason is invalid"));
            }
            if let Some(prompt_line) = payload.get("promptLine").filter(|v| !v.is_null()) {
                assert_visible_string(prompt_line, "Terminal prompt line", 8_192)?;
                if !payload
                    .get("bufferLineNumber")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n >= 1)
                {
                    return Err(invalid("Terminal prompt buffer line number is invalid"));
                }
            } else if payload
                .get("bufferLineNumber")
                .is_some_and(|v| !v.is_null())
            {
                return Err(invalid("Terminal prompt line number requires a prompt line"));
            }
        }
        TerminalProviderKind::Background => {
            assert_visible_string(
                payload.get("reason").unwrap_or(&Value::Null),
                "Terminal background reason",
                128,
            )?;
            assert_optional_color(
                payload.get("terminalBackground"),
                "Terminal background color",
            )?;
        }
        TerminalProviderKind::Theme => {
            assert_visible_string(
                payload.get("reason").unwrap_or(&Value::Null),
                "Terminal theme reason",
                128,
            )?;
            let current = payload
                .get("currentTheme")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid("Current terminal theme must be an object"))?;
            if !matches!(
                current.get("type").and_then(Value::as_str),
                Some("dark" | "light")
            ) {
                return Err(invalid("Current terminal theme type is invalid"));
            }
            let colors = current
                .get("colors")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid("Current terminal theme colors must be an object"))?;
            for key in TERMINAL_THEME_COLOR_KEYS {
                let Some(val) = colors.get(key).filter(|v| v.is_string()) else {
                    return Err(invalid(format!("Current terminal theme {key} is required")));
                };
                assert_optional_color(Some(val), &format!("Current terminal theme {key}"))?;
            }
            if colors
                .keys()
                .any(|k| !TERMINAL_THEME_COLOR_KEYS.contains(&k.as_str()))
            {
                return Err(invalid("Current terminal theme contains an unknown color"));
            }
        }
    }
    Ok(())
}

fn validate_text_ranges<F>(
    result: &Value,
    payload: &Value,
    label: &str,
    property: &str,
    mut check_item: F,
) -> Result<(), TransportError>
where
    F: FnMut(&serde_json::Map<String, Value>) -> Result<(), TransportError>,
{
    let obj = result
        .as_object()
        .ok_or_else(|| invalid(format!("{label} result must be an object")))?;
    let items = obj
        .get(property)
        .and_then(Value::as_array)
        .filter(|a| a.len() <= 64)
        .ok_or_else(|| invalid(format!("{label} result is invalid")))?;
    let line = payload
        .get("line")
        .and_then(Value::as_str)
        .filter(|s| utf16_len(s) <= 8_192)
        .ok_or_else(|| invalid(format!("{label} payload line is invalid")))?;
    let line_len = utf16_len(line) as u64;
    for candidate in items {
        let item = candidate
            .as_object()
            .ok_or_else(|| invalid(format!("{label} item must be an object")))?;
        let start = item
            .get("start")
            .and_then(Value::as_u64)
            .ok_or_else(|| invalid(format!("{label} range is invalid")))?;
        let length = item
            .get("length")
            .and_then(Value::as_u64)
            .filter(|l| *l >= 1)
            .ok_or_else(|| invalid(format!("{label} range is invalid")))?;
        if start > line_len || length > line_len - start {
            return Err(invalid(format!("{label} range is invalid")));
        }
        check_item(item)?;
    }
    Ok(())
}

pub fn validate_provider_ok_result(
    kind: TerminalProviderKind,
    value: &Value,
    payload: &Value,
) -> Result<(), TransportError> {
    assert_bounded_json(value, "Terminal Provider result")?;
    match kind {
        TerminalProviderKind::Completion => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal completion result must be an object"))?;
            let items = obj
                .get("items")
                .and_then(Value::as_array)
                .filter(|a| a.len() <= 100)
                .ok_or_else(|| invalid("Terminal completion items are invalid"))?;
            for candidate in items {
                let item = candidate
                    .as_object()
                    .ok_or_else(|| invalid("Terminal completion item must be an object"))?;
                let text = assert_visible_string(
                    item.get("text").unwrap_or(&Value::Null),
                    "Terminal completion text",
                    4_096,
                )?;
                if let Some(display) = item.get("displayText").filter(|v| !v.is_null()) {
                    let display_str =
                        assert_visible_string(display, "Terminal completion display text", 4_096)?;
                    if display_str != text {
                        return Err(invalid(
                            "Terminal completion display text must match the inserted text",
                        ));
                    }
                }
                if let Some(desc) = item.get("description").filter(|v| !v.is_null()) {
                    assert_visible_string(desc, "Terminal completion description", 2_048)?;
                }
                if let Some(score) = item.get("score").filter(|v| !v.is_null()) {
                    if !score.as_f64().is_some_and(f64::is_finite) {
                        return Err(invalid("Terminal completion score is invalid"));
                    }
                }
            }
        }
        TerminalProviderKind::Decoration => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal decoration result must be an object"))?;
            let rules = obj
                .get("rules")
                .and_then(Value::as_array)
                .filter(|a| a.len() <= 64)
                .ok_or_else(|| invalid("Terminal decoration rules are invalid"))?;
            for candidate in rules {
                let rule = candidate
                    .as_object()
                    .ok_or_else(|| invalid("Terminal decoration rule must be an object"))?;
                assert_visible_string(
                    rule.get("id").unwrap_or(&Value::Null),
                    "Terminal decoration rule ID",
                    128,
                )?;
                assert_visible_string(
                    rule.get("label").unwrap_or(&Value::Null),
                    "Terminal decoration rule label",
                    256,
                )?;
                let patterns = rule
                    .get("patterns")
                    .and_then(Value::as_array)
                    .filter(|p| (1..=16).contains(&p.len()))
                    .ok_or_else(|| invalid("Terminal decoration rule patterns are invalid"))?;
                for pat in patterns {
                    assert_visible_string(pat, "Terminal decoration pattern", 512)?;
                }
                let Some(color) = rule.get("color").filter(|v| v.is_string()) else {
                    return Err(invalid("Terminal decoration rule color is required"));
                };
                assert_optional_color(Some(color), "Terminal decoration rule color")?;
            }
        }
        TerminalProviderKind::Link => {
            validate_text_ranges(value, payload, "Terminal link", "links", |item| {
                let uri = assert_visible_string(
                    item.get("uri").unwrap_or(&Value::Null),
                    "Terminal link URI",
                    2_048,
                )?;
                let parsed =
                    url::Url::parse(uri).map_err(|_| invalid("Terminal link URI is invalid"))?;
                if !matches!(parsed.scheme(), "http" | "https")
                    || !parsed.username().is_empty()
                    || parsed.password().is_some()
                {
                    return Err(invalid("Terminal link URI is invalid"));
                }
                if let Some(label) = item.get("label").filter(|v| !v.is_null()) {
                    assert_visible_string(label, "Terminal link label", 256)?;
                }
                Ok(())
            })?;
        }
        TerminalProviderKind::Hover => {
            validate_text_ranges(value, payload, "Terminal hover", "hovers", |item| {
                assert_visible_string(
                    item.get("contents").unwrap_or(&Value::Null),
                    "Terminal hover contents",
                    2_048,
                )?;
                Ok(())
            })?;
        }
        TerminalProviderKind::Matcher => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal matcher result must be an object"))?;
            let lines = validate_matcher_lines(payload)?;
            let matches = obj
                .get("matches")
                .and_then(Value::as_array)
                .filter(|a| a.len() <= 64)
                .ok_or_else(|| invalid("Terminal matcher result is invalid"))?;
            for candidate in matches {
                let item = candidate
                    .as_object()
                    .ok_or_else(|| invalid("Terminal matcher item must be an object"))?;
                let line_id = assert_visible_string(
                    item.get("lineId").unwrap_or(&Value::Null),
                    "Terminal matcher line ID",
                    64,
                )?;
                let Some(&line_len) = lines.get(line_id) else {
                    return Err(invalid("Terminal matcher range is invalid"));
                };
                let start = item
                    .get("start")
                    .and_then(Value::as_u64)
                    .ok_or_else(|| invalid("Terminal matcher range is invalid"))?;
                let length = item
                    .get("length")
                    .and_then(Value::as_u64)
                    .filter(|l| *l >= 1)
                    .ok_or_else(|| invalid("Terminal matcher range is invalid"))?;
                if start > line_len as u64 || length > line_len as u64 - start {
                    return Err(invalid("Terminal matcher range is invalid"));
                }
                assert_visible_string(
                    item.get("label").unwrap_or(&Value::Null),
                    "Terminal matcher label",
                    256,
                )?;
                if let Some(sev) = item.get("severity").filter(|v| !v.is_null()) {
                    if !matches!(sev.as_str(), Some("info" | "warning" | "error" | "success")) {
                        return Err(invalid("Terminal matcher severity is invalid"));
                    }
                }
                assert_optional_color(item.get("color"), "Terminal matcher color")?;
            }
        }
        TerminalProviderKind::Semantic => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal semantic result must be an object"))?;
            assert_visible_string(
                payload.get("command").unwrap_or(&Value::Null),
                "Terminal semantic command",
                4_096,
            )?;
            if let Some(c) = obj.get("classification").filter(|v| !v.is_null()) {
                assert_visible_string(c, "Terminal semantic classification", 128)?;
            }
            if let Some(d) = obj.get("description").filter(|v| !v.is_null()) {
                assert_visible_string(d, "Terminal semantic description", 1_024)?;
            }
            if let Some(d) = obj.get("destructive").filter(|v| !v.is_null()) {
                if !d.is_boolean() {
                    return Err(invalid("Terminal semantic destructive flag is invalid"));
                }
            }
            if let Some(i) = obj.get("idempotent").filter(|v| !v.is_null()) {
                if !i.is_boolean() {
                    return Err(invalid("Terminal semantic idempotent flag is invalid"));
                }
            }
            if let Some(ann) = obj.get("annotations").filter(|v| !v.is_null()) {
                assert_annotations(ann, "Terminal semantic annotations")?;
            }
        }
        TerminalProviderKind::Prompt => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal prompt result must be an object"))?;
            if let Some(prompt_line) = payload.get("promptLine").filter(|v| !v.is_null()) {
                assert_visible_string(prompt_line, "Terminal prompt line", 8_192)?;
                if !payload
                    .get("bufferLineNumber")
                    .and_then(Value::as_u64)
                    .is_some_and(|n| n >= 1)
                {
                    return Err(invalid("Terminal prompt buffer line number is invalid"));
                }
            }
            assert_annotations(
                obj.get("annotations").unwrap_or(&Value::Null),
                "Terminal prompt annotations",
            )?;
        }
        TerminalProviderKind::Background => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal background result must be an object"))?;
            if let Some(refresh) = obj.get("refreshAfterMs").filter(|v| !v.is_null()) {
                if !refresh.as_u64().is_some_and(|ms| (250..=60_000).contains(&ms)) {
                    return Err(invalid("Terminal background refresh cadence is invalid"));
                }
            }
            let layers = obj
                .get("layers")
                .and_then(Value::as_array)
                .filter(|a| a.len() <= 4)
                .ok_or_else(|| invalid("Terminal background layers are invalid"))?;
            for candidate in layers {
                let layer = candidate
                    .as_object()
                    .ok_or_else(|| invalid("Terminal background layer must be an object"))?;
                assert_visible_string(
                    layer.get("id").unwrap_or(&Value::Null),
                    "Terminal background layer ID",
                    128,
                )?;
                let Some(color) = layer.get("color").filter(|v| v.is_string()) else {
                    return Err(invalid("Terminal background layer color is required"));
                };
                assert_optional_color(Some(color), "Terminal background layer color")?;
                if let Some(opacity) = layer.get("opacity").filter(|v| !v.is_null()) {
                    if !opacity
                        .as_f64()
                        .is_some_and(|v| v.is_finite() && (0.0..=0.35).contains(&v))
                    {
                        return Err(invalid("Terminal background layer opacity is invalid"));
                    }
                }
            }
        }
        TerminalProviderKind::Theme => {
            let obj = value
                .as_object()
                .ok_or_else(|| invalid("Terminal theme result must be an object"))?;
            if obj.keys().any(|k| k != "colors") {
                return Err(invalid("Terminal theme result contains an unknown property"));
            }
            let colors = obj
                .get("colors")
                .and_then(Value::as_object)
                .ok_or_else(|| invalid("Terminal theme colors must be an object"))?;
            for (k, v) in colors {
                if !TERMINAL_THEME_COLOR_KEYS.contains(&k.as_str()) {
                    return Err(invalid("Terminal theme result contains an unknown property"));
                }
                assert_optional_color(Some(v), &format!("Terminal theme {k}"))?;
            }
        }
    }
    Ok(())
}
