use super::*;

/// Official `validateAndNormalizeRemoteDesktopActions` (`domain/remoteDesktopActionCodec.ts:775-817`).
pub fn validate_and_normalize_remote_desktop_actions(
    raw: &Value,
) -> Result<Vec<RemoteDesktopAction>, String> {
    let owned;
    let list_val = match raw {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                return Err("actions must be a non-empty JSON array of 1-12 actions.".into());
            }
            owned = serde_json::from_str::<Value>(trimmed)
                .map_err(|e| format!("actions must be valid JSON: {e}."))?;
            &owned
        }
        other => other,
    };
    let arr = list_val
        .as_array()
        .ok_or_else(|| "actions must be an array of 1-12 action objects.".to_owned())?;
    if arr.is_empty() {
        return Err("actions must contain at least 1 action.".into());
    }
    if arr.len() > MAX_REMOTE_DESKTOP_ACTIONS_PER_CALL {
        return Err(format!(
            "Too many actions ({}). Maximum is {MAX_REMOTE_DESKTOP_ACTIONS_PER_CALL} actions per call.",
            arr.len()
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        out.push(validate_single_action(item, idx)?);
    }
    Ok(out)
}

pub(super) fn classify_high_risk_key_chord(key_spec: &str) -> Option<(String, String)> {
    let parsed = parse_key_chord(key_spec)?;
    let has = |m: RemoteDesktopModifierKey| parsed.modifiers.contains(&m);
    let main = parsed.main_key.as_str();
    let formatted = format_parsed_key_chord(&parsed);

    if has(RemoteDesktopModifierKey::Ctrl)
        && has(RemoteDesktopModifierKey::Alt)
        && !has(RemoteDesktopModifierKey::Shift)
        && !has(RemoteDesktopModifierKey::Meta)
        && main == "Delete"
    {
        return Some((
            formatted,
            "System attention / security screen chord (Ctrl+Alt+Delete)".into(),
        ));
    }
    if has(RemoteDesktopModifierKey::Ctrl)
        && has(RemoteDesktopModifierKey::Alt)
        && !has(RemoteDesktopModifierKey::Shift)
        && !has(RemoteDesktopModifierKey::Meta)
        && main == "End"
    {
        return Some((
            formatted,
            "Nested RDP security attention chord (Ctrl+Alt+End)".into(),
        ));
    }
    if has(RemoteDesktopModifierKey::Ctrl)
        && has(RemoteDesktopModifierKey::Alt)
        && main == "Backspace"
    {
        return Some((
            formatted,
            "X11 display server termination chord (Ctrl+Alt+Backspace)".into(),
        ));
    }
    if has(RemoteDesktopModifierKey::Ctrl)
        && has(RemoteDesktopModifierKey::Alt)
        && matches!(main, "F1" | "F2" | "F3" | "F4" | "F5" | "F6" | "F7")
    {
        let reason = format!("Virtual terminal switch chord ({formatted})");
        return Some((formatted, reason));
    }
    if has(RemoteDesktopModifierKey::Alt)
        && !has(RemoteDesktopModifierKey::Ctrl)
        && !has(RemoteDesktopModifierKey::Meta)
        && main == "F4"
    {
        return Some((
            formatted,
            "Close active window / shutdown dialog chord (Alt+F4)".into(),
        ));
    }
    if has(RemoteDesktopModifierKey::Ctrl)
        && has(RemoteDesktopModifierKey::Shift)
        && !has(RemoteDesktopModifierKey::Alt)
        && !has(RemoteDesktopModifierKey::Meta)
        && main == "Escape"
    {
        return Some((
            formatted,
            "Task Manager system chord (Ctrl+Shift+Escape)".into(),
        ));
    }
    if has(RemoteDesktopModifierKey::Meta)
        && !has(RemoteDesktopModifierKey::Ctrl)
        && !has(RemoteDesktopModifierKey::Alt)
    {
        match main {
            "r" => return Some((formatted, "Windows Run command launcher chord (Win+R)".into())),
            "l" => return Some((formatted, "Workstation lock screen chord (Win+L)".into())),
            "x" => {
                return Some((
                    formatted,
                    "Windows administrative Power User menu chord (Win+X)".into(),
                ));
            }
            "q" => return Some((formatted, "Application quit chord (Cmd+Q / Meta+Q)".into())),
            _ => {}
        }
    }
    if has(RemoteDesktopModifierKey::Alt) && main == "PrintScreen" {
        return Some((formatted, "System request / SysRq chord".into()));
    }
    None
}

/// Official `isHighRiskRemoteDesktopAction` (`domain/remoteDesktopActionCodec.ts:878-881`).
pub fn is_high_risk_remote_desktop_action(action: &RemoteDesktopAction) -> bool {
    match action {
        RemoteDesktopAction::Key { key } => classify_high_risk_key_chord(key).is_some(),
        _ => false,
    }
}

/// Official `findHighRiskRemoteDesktopActions` (`domain/remoteDesktopActionCodec.ts:886-904`).
pub fn find_high_risk_remote_desktop_actions(
    actions: &[RemoteDesktopAction],
) -> Vec<HighRiskRemoteDesktopActionMatch> {
    let mut matches = Vec::new();
    for (index, action) in actions.iter().enumerate() {
        if let RemoteDesktopAction::Key { key } = action {
            if let Some((chord, reason)) = classify_high_risk_key_chord(key) {
                matches.push(HighRiskRemoteDesktopActionMatch {
                    index,
                    action: action.clone(),
                    chord,
                    reason,
                });
            }
        }
    }
    matches
}

/// Official `findHighRiskRemoteDesktopActionsFromInput` (`domain/remoteDesktopActionCodec.ts:910-950`):
/// inspects raw tool input pre-validation, falling back to per-item scan even when a sibling action is malformed.
pub fn find_high_risk_remote_desktop_actions_from_input(
    input: &Value,
) -> Vec<HighRiskRemoteDesktopActionMatch> {
    let raw_actions = input
        .as_object()
        .and_then(|obj| obj.get("actions"))
        .unwrap_or(input);
    if let Ok(normalized) = validate_and_normalize_remote_desktop_actions(raw_actions) {
        return find_high_risk_remote_desktop_actions(&normalized);
    }
    let owned;
    let list_val = match raw_actions {
        Value::String(s) => match serde_json::from_str::<Value>(s) {
            Ok(v) => {
                owned = v;
                &owned
            }
            Err(_) => return Vec::new(),
        },
        other => other,
    };
    let Some(arr) = list_val.as_array() else {
        return Vec::new();
    };
    let mut matches = Vec::new();
    for (index, item) in arr.iter().enumerate() {
        if let Some(obj) = item.as_object() {
            let is_key = obj
                .get("type")
                .and_then(Value::as_str)
                .is_some_and(|t| t.trim().eq_ignore_ascii_case("key"));
            if is_key {
                if let Some(key) = obj.get("key").and_then(Value::as_str) {
                    if let Some((chord, reason)) = classify_high_risk_key_chord(key) {
                        matches.push(HighRiskRemoteDesktopActionMatch {
                            index,
                            action: RemoteDesktopAction::Key { key: chord.clone() },
                            chord,
                            reason,
                        });
                    }
                }
            }
        }
    }
    matches
}

pub(super) fn is_aws_access_key(s: &str) -> bool {
    let rest = s.strip_prefix("AKIA").or_else(|| s.strip_prefix("ASIA"));
    rest.is_some_and(|r| r.len() >= 16 && r.bytes().take(16).all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()))
}

pub(super) fn is_google_api_key(s: &str) -> bool {
    s.strip_prefix("AIza").is_some_and(|r| {
        r.len() >= 20
            && r.bytes()
                .take(20)
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    })
}

pub(super) fn is_jwt_like(s: &str) -> bool {
    let Some((p1, rest)) = s.split_once('.') else {
        return false;
    };
    let p2 = rest.split('.').next().unwrap_or("");
    let ok_seg = |seg: &str| {
        seg.starts_with("eyJ")
            && seg.len() >= 11
            && seg
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    ok_seg(p1) && ok_seg(p2)
}

pub(super) fn has_auth_header_prefix(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    let rest = lower
        .strip_prefix("bearer")
        .or_else(|| lower.strip_prefix("basic"));
    rest.is_some_and(|r| {
        let mut chars = r.chars();
        chars.next().is_some_and(char::is_whitespace)
            && r.trim_start()
                .split_whitespace()
                .next()
                .is_some_and(|tok| tok.len() >= 8)
    })
}

pub(super) fn has_pem_private_key(s: &str) -> bool {
    if let Some(idx) = s.find("-----BEGIN ") {
        let after = &s[idx + "-----BEGIN ".len()..];
        if let Some(end) = after.find("PRIVATE KEY-----") {
            return after[..end]
                .bytes()
                .all(|b| b.is_ascii_uppercase() || b == b' ');
        }
    }
    false
}

pub(super) fn has_secret_assignment(s: &str) -> bool {
    const KEYS: &[&str] = &[
        "password",
        "passwd",
        "pwd",
        "secret",
        "token",
        "api_key",
        "api-key",
        "apikey",
        "access_key",
        "access-key",
        "accesskey",
    ];
    let lower = s.to_ascii_lowercase();
    for key in KEYS {
        let mut search_from = 0;
        while let Some(rel) = lower[search_from..].find(key) {
            let pos = search_from + rel;
            let boundary_ok = pos == 0
                || matches!(
                    lower.as_bytes()[pos - 1],
                    b' ' | b'\t' | b'\r' | b'\n' | b'&' | b';'
                );
            if boundary_ok {
                let after = lower[pos + key.len()..].trim_start();
                if let Some(rhs) = after.strip_prefix('=').or_else(|| after.strip_prefix(':')) {
                    if rhs.trim_start().chars().next().is_some() {
                        return true;
                    }
                }
            }
            search_from = pos + key.len();
        }
    }
    false
}

/// Official `looksLikeRemoteDesktopSecret` (`domain/remoteDesktopActionCodec.ts:963-988`).
pub fn looks_like_remote_desktop_secret(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let known_prefix = trimmed.starts_with("sk-")
        || trimmed.starts_with("pk_live_")
        || trimmed.starts_with("pk_test_")
        || trimmed.starts_with("ghp_")
        || trimmed.starts_with("gho_")
        || trimmed.starts_with("ghu_")
        || trimmed.starts_with("github_pat_")
        || trimmed.starts_with("glpat-")
        || trimmed.starts_with("xoxb-")
        || trimmed.starts_with("xoxa-")
        || trimmed.starts_with("xoxp-")
        || trimmed.starts_with("xoxr-")
        || trimmed.starts_with("xoxs-");
    if known_prefix
        || is_aws_access_key(trimmed)
        || is_google_api_key(trimmed)
        || has_auth_header_prefix(trimmed)
        || is_jwt_like(trimmed)
        || has_pem_private_key(trimmed)
        || has_secret_assignment(trimmed)
    {
        return true;
    }

    let is_windows_drive_path = trimmed.len() >= 3
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
        && trimmed.as_bytes()[2] == b'\\';
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.chars().count() >= 16
        && !trimmed.chars().any(char::is_whitespace)
        && !lower.starts_with("http://")
        && !lower.starts_with("https://")
        && !trimmed.starts_with('/')
        && !is_windows_drive_path
        && !trimmed.starts_with("--")
    {
        let has_lower = trimmed.bytes().any(|b| b.is_ascii_lowercase());
        let has_upper = trimmed.bytes().any(|b| b.is_ascii_uppercase());
        let has_digit = trimmed.bytes().any(|b| b.is_ascii_digit());
        let has_symbol = trimmed.bytes().any(|b| !b.is_ascii_alphanumeric());
        let classes = usize::from(has_lower)
            + usize::from(has_upper)
            + usize::from(has_digit)
            + usize::from(has_symbol);
        if classes >= 3 {
            return true;
        }
    }
    false
}

/// Official `sanitizeRemoteDesktopActionsForAudit` (`domain/remoteDesktopActionCodec.ts:994-1003`).
pub fn sanitize_remote_desktop_actions_for_audit(
    actions: &[RemoteDesktopAction],
) -> Vec<RemoteDesktopAction> {
    actions
        .iter()
        .map(|action| match action {
            RemoteDesktopAction::Type { text } if looks_like_remote_desktop_secret(text) => {
                RemoteDesktopAction::Type {
                    text: "[REDACTED]".into(),
                }
            }
            other => other.clone(),
        })
        .collect()
}

/// Official `summarizeRemoteDesktopActions` (`domain/remoteDesktopActionCodec.ts:1054-1061`).
pub fn summarize_remote_desktop_actions(
    actions: &[RemoteDesktopAction],
    redact_secrets: bool,
) -> String {
    actions
        .iter()
        .map(|a| match a {
            RemoteDesktopAction::Click {
                x,
                y,
                button,
                click_count,
                modifiers,
            } => {
                let prefix = match button {
                    RemoteDesktopMouseButton::Right => "Right-click",
                    RemoteDesktopMouseButton::Middle => "Middle-click",
                    RemoteDesktopMouseButton::Left => match click_count {
                        2 => "Double-click",
                        3 => "Triple-click",
                        _ => "Click",
                    },
                };
                let mod_suffix = modifiers
                    .as_ref()
                    .filter(|m| !m.is_empty())
                    .map(|ms| {
                        let joined = ms
                            .iter()
                            .map(|m| m.display_label())
                            .collect::<Vec<_>>()
                            .join("+");
                        format!(" [{joined}]")
                    })
                    .unwrap_or_default();
                format!("{prefix} ({x}, {y}){mod_suffix}")
            }
            RemoteDesktopAction::Move { x, y } => format!("Move ({x}, {y})"),
            RemoteDesktopAction::Drag {
                from_x,
                from_y,
                to_x,
                to_y,
                ..
            } => format!("Drag ({from_x}, {from_y}) -> ({to_x}, {to_y})"),
            RemoteDesktopAction::Scroll {
                x,
                y,
                delta_x,
                delta_y,
            } => {
                let dir = if *delta_y > 0 {
                    "down"
                } else if *delta_y < 0 {
                    "up"
                } else if *delta_x > 0 {
                    "right"
                } else {
                    "left"
                };
                format!("Scroll {dir} ({x}, {y})")
            }
            RemoteDesktopAction::Type { text } => {
                if redact_secrets && looks_like_remote_desktop_secret(text) {
                    "Type \"[REDACTED]\"".into()
                } else {
                    let single = text.replace("\r\n", "\\n").replace('\n', "\\n");
                    let truncated = if single.chars().count() > 40 {
                        let prefix: String = single.chars().take(37).collect();
                        format!("{prefix}...")
                    } else {
                        single
                    };
                    format!("Type \"{truncated}\"")
                }
            }
            RemoteDesktopAction::Key { key } => format!("Press {key}"),
            RemoteDesktopAction::Wait { ms } => format!("Wait {ms}ms"),
        })
        .collect::<Vec<_>>()
        .join(" -> ")
}

