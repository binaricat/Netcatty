//! Bounded terminal lifecycle event normalization for `api.terminals.onDidChange`.
//!
//! Mirrors Electron `terminalProviderService.cjs:57-70,132-183`:
//! only fixed lifecycle event types and bounded session metadata are ever forwarded
//! to plugins; raw command text and terminal output are strictly excluded.

use serde_json::{Map, Value as Json};

const MAX_EVENT_JSON_BYTES: usize = 128 * 1024;

const EVENT_TYPES: &[&str] = &[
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

const STATUSES: &[&str] = &["connecting", "connected", "disconnected"];
const SHELL_TYPES: &[&str] = &["posix", "fish", "powershell", "cmd", "unknown"];

fn bounded_str(value: &Json, max: usize) -> Option<String> {
    let text = value.as_str()?;
    if text.is_empty() || text.len() > max || text.contains('\0') {
        return None;
    }
    Some(text.to_owned())
}

fn valid_protocol(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 256
        && text
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_alphanumeric())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'-'))
}

fn bounded_dim(value: &Json) -> Option<u64> {
    let n = value.as_u64()?;
    (1..=16_384).contains(&n).then_some(n)
}

/// Validate and project one terminal lifecycle event into the exact Electron contract.
/// Unknown fields (including any command text or raw output) are dropped.
pub fn normalize_terminal_event(value: &Json) -> Result<Json, &'static str> {
    let obj = value
        .as_object()
        .ok_or("Terminal session event is invalid")?;
    let event_type = obj
        .get("type")
        .and_then(Json::as_str)
        .filter(|t| EVENT_TYPES.contains(t))
        .ok_or("Terminal session event type is invalid")?;
    let raw_session = obj
        .get("session")
        .and_then(Json::as_object)
        .ok_or("Terminal session snapshot must be an object")?;

    let session_id = raw_session
        .get("sessionId")
        .and_then(|v| bounded_str(v, 256))
        .ok_or("Terminal session ID is invalid")?;
    let protocol = raw_session
        .get("protocol")
        .and_then(Json::as_str)
        .filter(|p| valid_protocol(p))
        .ok_or("Terminal session protocol is invalid")?;
    let status = raw_session
        .get("status")
        .and_then(Json::as_str)
        .filter(|s| STATUSES.contains(s))
        .ok_or("Terminal session status is invalid")?;

    let mut session = Map::new();
    session.insert("sessionId".into(), Json::String(session_id));
    session.insert("protocol".into(), Json::String(protocol.to_owned()));
    session.insert("status".into(), Json::String(status.to_owned()));

    if let Some(v) = raw_session.get("hostId").filter(|v| !v.is_null()) {
        session.insert(
            "hostId".into(),
            Json::String(bounded_str(v, 512).ok_or("Terminal host ID is invalid")?),
        );
    }
    if let Some(v) = raw_session.get("workspaceId").filter(|v| !v.is_null()) {
        session.insert(
            "workspaceId".into(),
            Json::String(bounded_str(v, 512).ok_or("Terminal workspace ID is invalid")?),
        );
    }
    if let Some(v) = raw_session.get("cwd").filter(|v| !v.is_null()) {
        session.insert(
            "cwd".into(),
            Json::String(bounded_str(v, 4096).ok_or("Terminal working directory is invalid")?),
        );
    }
    if let Some(v) = raw_session.get("title").filter(|v| !v.is_null()) {
        session.insert(
            "title".into(),
            Json::String(bounded_str(v, 1024).ok_or("Terminal title is invalid")?),
        );
    }
    if let Some(v) = raw_session.get("shellType").filter(|v| !v.is_null()) {
        let shell = v
            .as_str()
            .filter(|s| SHELL_TYPES.contains(s))
            .ok_or("Terminal session shell type is invalid")?;
        session.insert("shellType".into(), Json::String(shell.to_owned()));
    }
    if let Some(v) = raw_session.get("cols").filter(|v| !v.is_null()) {
        session.insert(
            "cols".into(),
            Json::Number(bounded_dim(v).ok_or("Terminal session column count is invalid")?.into()),
        );
    }
    if let Some(v) = raw_session.get("rows").filter(|v| !v.is_null()) {
        session.insert(
            "rows".into(),
            Json::Number(bounded_dim(v).ok_or("Terminal session row count is invalid")?.into()),
        );
    }
    if let Some(v) = raw_session.get("alternateScreen").filter(|v| !v.is_null()) {
        let alt = v
            .as_bool()
            .ok_or("Terminal alternate-screen state is invalid")?;
        session.insert("alternateScreen".into(), Json::Bool(alt));
    }

    let mut out = Map::new();
    out.insert("type".into(), Json::String(event_type.to_owned()));
    out.insert("session".into(), Json::Object(session));
    if let Some(v) = obj.get("exitCode").filter(|v| !v.is_null()) {
        let code = v.as_i64().ok_or("Terminal session exit code is invalid")?;
        out.insert("exitCode".into(), Json::Number(code.into()));
    }

    let normalized = Json::Object(out);
    if normalized.to_string().len() > MAX_EVENT_JSON_BYTES {
        return Err("Terminal session event exceeds size limit");
    }
    Ok(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn normalizes_valid_lifecycle_events_and_strips_raw_command_or_output() {
        let raw = json!({
            "type": "commandCompleted",
            "exitCode": 0,
            "commandText": "secret-password-cmd",
            "output": "raw terminal output",
            "session": {
                "sessionId": "sess-1",
                "hostId": "host-1",
                "workspaceId": "ws-1",
                "protocol": "ssh",
                "status": "connected",
                "cwd": "/var/www",
                "title": "prod",
                "shellType": "posix",
                "cols": 120,
                "rows": 40,
                "alternateScreen": false,
                "password": "never"
            }
        });
        let normalized = normalize_terminal_event(&raw).unwrap();
        assert_eq!(normalized["type"], "commandCompleted");
        assert_eq!(normalized["exitCode"], 0);
        assert!(normalized.get("commandText").is_none());
        assert!(normalized.get("output").is_none());
        assert!(normalized["session"].get("password").is_none());
        assert_eq!(normalized["session"]["cols"], 120);
        assert_eq!(normalized["session"]["shellType"], "posix");
    }

    #[test]
    fn rejects_invalid_event_types_protocols_or_dimensions() {
        assert!(normalize_terminal_event(&json!({
            "type": "rawOutput",
            "session": {"sessionId": "s1", "protocol": "ssh", "status": "connected"}
        }))
        .is_err());
        assert!(normalize_terminal_event(&json!({
            "type": "resized",
            "session": {"sessionId": "s1", "protocol": "ssh", "status": "connected", "cols": 0}
        }))
        .is_err());
        assert!(normalize_terminal_event(&json!({
            "type": "created",
            "session": {"sessionId": "s1", "protocol": "bad protocol!", "status": "connected"}
        }))
        .is_err());
    }
}
