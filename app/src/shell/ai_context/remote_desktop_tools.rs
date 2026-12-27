//! `remote_desktop_read_screen` / `remote_desktop_act`
//! (`harness.remote_desktop.read_screen`, `harness.remote_desktop.act`).
//!
//! Ported from `infrastructure/ai/harness/capabilityTools.ts:467-793`. Scope,
//! protocol and connection validation plus the reply shapes follow the official
//! tool; frame capture reuses the live remote desktop controller and the shared
//! capture encoder, and action injection reuses `execute_ai_actions`.

use serde_json::{Value, json};

use crate::chrome::remote_desktop_pane::RemoteDesktopSnipRect;
use crate::runtime::rdp_vnc_runtime::AI_PRIVACY_LOCK;

pub(super) const NO_SESSION: &str =
    "No VNC or RDP remote desktop session is available in the current AI scope.";
pub(super) const AMBIGUOUS_SESSION: &str =
    "sessionId is required because the current AI scope contains multiple remote desktop sessions.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct DesktopSession {
    pub id: String,
    pub label: String,
    pub hostname: String,
    pub protocol: String,
    pub connected: bool,
}

pub(super) fn is_remote_desktop_protocol(protocol: &str) -> bool {
    protocol.eq_ignore_ascii_case("vnc") || protocol.eq_ignore_ascii_case("rdp")
}

fn sessions_from_environment(environment: &Value) -> Vec<DesktopSession> {
    environment["hosts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|host| {
            Some(DesktopSession {
                id: host["sessionId"].as_str()?.to_owned(),
                label: host["label"].as_str().unwrap_or_default().to_owned(),
                hostname: host["hostname"].as_str().unwrap_or_default().to_owned(),
                protocol: host["protocol"].as_str().unwrap_or_default().to_owned(),
                connected: host["connected"].as_bool().unwrap_or(false),
            })
        })
        .collect()
}

/// Official scope/protocol/connection resolution (`capabilityTools.ts:481-520, 624-660`).
/// `with_codes` adds the `code` field the official `act` tool reports.
pub(super) fn resolve_session(
    environment: &Value,
    args: &Value,
    with_codes: bool,
) -> Result<DesktopSession, Value> {
    let fail = |code: &str, message: String| {
        let mut value = json!({"ok": false, "error": message});
        if with_codes {
            value["code"] = json!(code);
        }
        value
    };
    let sessions = sessions_from_environment(environment);
    let remote_desktops: Vec<&DesktopSession> = sessions
        .iter()
        .filter(|session| is_remote_desktop_protocol(&session.protocol))
        .collect();
    let requested = args
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(ToOwned::to_owned);
    let session_id = requested.or_else(|| {
        (remote_desktops.len() == 1).then(|| remote_desktops[0].id.clone())
    });
    let Some(session_id) = session_id else {
        return Err(fail(
            "INVALID_SCOPE",
            if remote_desktops.is_empty() {
                NO_SESSION.to_string()
            } else {
                AMBIGUOUS_SESSION.to_string()
            },
        ));
    };
    let Some(session) = sessions.iter().find(|session| session.id == session_id) else {
        return Err(fail(
            "OUT_OF_SCOPE",
            format!("Remote desktop session \"{session_id}\" is not in the current AI scope."),
        ));
    };
    if !is_remote_desktop_protocol(&session.protocol) {
        return Err(fail(
            "UNSUPPORTED_PROTOCOL",
            format!(
                "Session \"{session_id}\" is not a VNC/RDP remote desktop session. Use {} for terminal sessions.",
                if with_codes {
                    "terminal_execute"
                } else {
                    "terminal_read_context"
                }
            ),
        ));
    }
    if !session.connected {
        return Err(fail(
            "SESSION_DISCONNECTED",
            format!(
                "Remote desktop session \"{session_id}\" is disconnected. Ask the user to reconnect it first."
            ),
        ));
    }
    if crate::chrome::remote_desktop_pane::is_ai_read_blocked(&session.id) {
        return Err(fail("PRIVACY_LOCK", AI_PRIVACY_LOCK.into()));
    }
    Ok(session.clone())
}

/// Official `parseOptionalBooleanFlag` (`capabilityTools.ts:283-292`).
pub(super) fn optional_flag(value: Option<&Value>, default: bool) -> bool {
    match value {
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" => true,
            "false" | "0" | "no" => false,
            _ => default,
        },
        _ => default,
    }
}

/// Official `normalizeRemoteDesktopQuality`: anything but `high` is `standard`.
pub(super) fn normalize_quality(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str).map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("high") => "high",
        _ => "standard",
    }
}

/// Flat permille crop parameters; all four must be supplied together.
pub(super) fn parse_crop(args: &Value) -> Result<Option<RemoteDesktopSnipRect>, String> {
    let names = ["cropX", "cropY", "cropWidth", "cropHeight"];
    let present: Vec<Option<f64>> = names
        .iter()
        .map(|name| args.get(*name).and_then(Value::as_f64))
        .collect();
    if present.iter().all(Option::is_none) {
        return Ok(None);
    }
    if present.iter().any(Option::is_none) {
        return Err(
            "cropX, cropY, cropWidth, and cropHeight must be provided together.".to_string(),
        );
    }
    let values: Vec<f64> = present.into_iter().flatten().collect();
    let [x, y, width, height] = values[..] else {
        return Err("cropX, cropY, cropWidth, and cropHeight must be provided together.".to_string());
    };
    let in_range = |value: f64, min: f64, max: f64| value.is_finite() && value >= min && value <= max;
    if !in_range(x, 0., 1000.)
        || !in_range(y, 0., 1000.)
        || !in_range(width, 1., 1000.)
        || !in_range(height, 1., 1000.)
    {
        return Err(
            "crop coordinates must be 0-1000 permille, with cropWidth and cropHeight at least 1."
                .to_string(),
        );
    }
    Ok(Some(RemoteDesktopSnipRect {
        x: x.round() as u16,
        y: y.round() as u16,
        width: width.round() as u16,
        height: height.round() as u16,
        pixel_width: 0,
        pixel_height: 0,
    }))
}

/// Official `settleMs` handling: default 350, clamped to 0..=3000.
pub(super) fn settle_ms(args: &Value) -> u64 {
    let raw = args
        .get("settleMs")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .unwrap_or(350.);
    raw.round().clamp(0., 3000.) as u64
}

/// The official tool takes `actions` as a JSON array string, so the count has to parse it
/// the same way `execute_ai_actions` does; a real run reported `totalActions: 0` while four
/// actions were executed because only a JSON array was counted here.
pub(super) fn action_count(args: &Value) -> usize {
    let Some(raw) = args.get("actions") else {
        return 0;
    };
    let parsed = match raw {
        Value::String(text) => serde_json::from_str::<Value>(text.trim()).ok(),
        other => Some(other.clone()),
    };
    parsed
        .as_ref()
        .and_then(Value::as_array)
        .map(Vec::len)
        .unwrap_or(0)
}

pub(super) struct Delivery {
    pub sender: async_channel::Sender<netcatty_transport::ai::DesktopFrame>,
    pub current: Box<dyn Fn() -> bool + Send + Sync>,
}

/// Capture the live framebuffer and return the official capture metadata.
/// `Err((code, message))` mirrors the official `captureRemoteDesktopFrame` failure shape.
pub(super) async fn capture(
    controller: &crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController,
    session: &DesktopSession,
    args: &Value,
    crop: Option<RemoteDesktopSnipRect>,
    delivery: Option<Delivery>,
) -> Result<Value, (&'static str, String)> {
    use crate::model::SessionStatus;

    if crate::chrome::remote_desktop_pane::is_ai_read_blocked(&session.id) {
        return Err(("PRIVACY_LOCK", AI_PRIVACY_LOCK.into()));
    }
    let grid = optional_flag(args.get("grid"), false);
    let mut crop = crop;
    if let (true, Some(rect)) = (grid, &mut crop) {
        if rect.x >= 1000 || rect.y >= 1000 {
            return Err(("INVALID_CROP", "Crop starts outside the desktop.".into()));
        }
        rect.width = rect.width.min(1000 - rect.x);
        rect.height = rect.height.min(1000 - rect.y);
    }
    let snapshot = controller.snapshot(&session.id).ok_or((
        "SESSION_NOT_FOUND",
        format!("Remote desktop session \"{}\" is no longer available.", session.id),
    ))?;
    if snapshot.status != SessionStatus::Connected {
        return Err((
            "SESSION_DISCONNECTED",
            format!(
                "Remote desktop session \"{}\" is disconnected. Ask the user to reconnect it first.",
                session.id
            ),
        ));
    }
    let frame = snapshot
        .render_image
        .ok_or(("CAPTURE_FAILED", "Failed to capture remote desktop screen.".to_string()))?;
    let high = normalize_quality(args.get("quality")) == "high";
    encode_capture(&frame.capture(), session, crop, grid, high, delivery)
}

fn encode_capture(
    frame: &gpui_kit::RenderImage,
    session: &DesktopSession,
    crop: Option<RemoteDesktopSnipRect>,
    grid: bool,
    high: bool,
    delivery: Option<Delivery>,
) -> Result<Value, (&'static str, String)> {
    use crate::chrome::side_panel::ai_chat::desktop_frame;
    let (media, bytes, width, height) = desktop_frame::encode_bytes(frame, crop, grid, high)
        .ok_or(("CAPTURE_FAILED", "Failed to capture remote desktop screen.".to_string()))?;
    let capture = uuid::Uuid::new_v4().to_string();
    let mut meta = json!({
        "captureId": capture,
        "width": width,
        "height": height,
        "naturalWidth": frame.size(0).width.0,
        "naturalHeight": frame.size(0).height.0,
        "mediaType": media,
        "capturedAt": chrono::Utc::now().timestamp_millis(),
        "byteLength": bytes.len(),
    });
    if grid {
        meta["grid"] = json!(true);
    }
    if let Some(crop) = crop {
        meta["crop"] = json!({"x": crop.x, "y": crop.y, "width": crop.width, "height": crop.height});
    }
    let queued = delivery.is_some_and(|d| {
        (d.current)() && d.sender.try_send(netcatty_transport::ai::DesktopFrame {
            session: session.id.clone(), capture, media, bytes, current: d.current,
        }).is_ok()
    });
    if !queued {
        meta["note"] = json!("Screenshot not shared. Attach it manually from the remote desktop toolbar if needed.");
    }
    Ok(meta)
}

/// Official `harness.remote_desktop.read_screen` reply (`capabilityTools.ts:467-613`).
pub(super) async fn read_screen(
    controller: &crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController,
    session: &DesktopSession,
    args: &Value,
    crop: Option<RemoteDesktopSnipRect>,
    delivery: Option<Delivery>,
) -> Value {
    match capture(controller, session, args, crop, delivery).await {
        Err((code, error)) => json!({"ok": false, "code": code, "error": error}),
        Ok(meta) => {
            let mut reply = json!({
                "ok": true,
                "sessionId": session.id,
                "protocol": session.protocol.to_lowercase(),
                "hostLabel": session.label,
                "hostname": session.hostname,
            });
            if let Some(object) = meta.as_object() {
                for (key, value) in object {
                    reply[key.clone()] = value.clone();
                }
            }
            reply
        }
    }
}

/// Official `harness.remote_desktop.act` reply (`capabilityTools.ts:614-793`).
pub(super) async fn act(
    controller: &crate::runtime::rdp_vnc_runtime::LiveRemoteDesktopController,
    session: &DesktopSession,
    chat_id: &str,
    args: &Value,
    delivery: Option<Delivery>,
    cancel: &tokio_util::sync::CancellationToken,
) -> Value {
    use netcatty_transport::types::TransportError;

    let is_rdp = session.protocol.eq_ignore_ascii_case("rdp");
    let total = action_count(args);
    let raw = args.get("actions").cloned().unwrap_or(Value::Null);
    let allow_high_risk = netcatty_transport::ai::consume_fresh_high_risk_approval(args);
    let started = std::time::Instant::now();
    let mut completed = 0;
    let executed = controller
        .execute_ai_actions_counted(&session.id, &raw, is_rdp, allow_high_risk, cancel, &mut completed)
        .await;
    let duration = started.elapsed().as_millis() as u64;
    let reply = match executed {
        Err(error) => {
            let code = match &error {
                TransportError::Protocol(_) => "INVALID_ACTIONS",
                TransportError::Cancelled => "USER_PREEMPTED",
                TransportError::PermissionDenied(reason) if reason == AI_PRIVACY_LOCK => "PRIVACY_LOCK",
                TransportError::PermissionDenied(_) => "HIGH_RISK_ACTIONS",
                _ => "EXECUTION_FAILED",
            };
            json!({
                "ok": false,
                "code": code,
                "error": match &error {
                    TransportError::Protocol(message) => message.clone(),
                    _ => error.to_string(),
                },
                "sessionId": session.id,
                "protocol": session.protocol.to_lowercase(),
                "completedActions": completed,
                "totalActions": total,
                "durationMs": duration,
            })
        }
        Ok(summary) => {
            let mut reply = json!({
                "ok": true,
                "sessionId": session.id,
                "protocol": session.protocol.to_lowercase(),
                "hostLabel": session.label,
                "hostname": session.hostname,
                "completedActions": total,
                "totalActions": total,
                "durationMs": duration,
                "summary": summary,
            });
            if optional_flag(args.get("captureAfter"), true) {
                let settle = settle_ms(args);
                if settle > 0 {
                    tokio::time::sleep(std::time::Duration::from_millis(settle)).await;
                }
                match capture(controller, session, args, None, delivery).await {
                    Ok(meta) => {
                        if let Some(object) = meta.as_object() {
                            for (key, value) in object {
                                reply[key.clone()] = value.clone();
                            }
                        }
                    }
                    Err((code, error)) => {
                        reply["captureError"] = json!(error);
                        reply["captureErrorCode"] = json!(code);
                    }
                }
            }
            reply
        }
    };
    let mut entry = audit_entry(session, &raw, &reply, completed, duration);
    entry.chat_session_id = (!chat_id.is_empty()).then(|| chat_id.to_owned());
    crate::chrome::remote_desktop_pane::push_remote_desktop_audit_entry(entry);
    reply
}

fn audit_entry(
    session: &DesktopSession,
    raw: &Value,
    reply: &Value,
    completed: usize,
    duration: u64,
) -> crate::chrome::remote_desktop_pane::RemoteDesktopAuditEntry {
    use crate::chrome::remote_desktop_pane::{RemoteDesktopAuditEntry, RemoteDesktopAuditOutcome as Outcome};
    use netcatty_domain::remote_desktop::{
        find_high_risk_remote_desktop_actions_from_input, summarize_remote_desktop_actions,
        validate_and_normalize_remote_desktop_actions,
    };
    let code = reply["code"].as_str();
    let outcome = match code {
        Some("USER_PREEMPTED") => Outcome::Preempted,
        Some("PRIVACY_LOCK") => Outcome::Blocked,
        Some("HIGH_RISK_ACTIONS") => Outcome::Denied,
        Some(_) => Outcome::Error,
        None => Outcome::Ok,
    };
    // Validation and transport errors can quote arbitrary input. Keep only
    // the stable code and the secret-redacted summary in the local journal.
    let actions = validate_and_normalize_remote_desktop_actions(raw).unwrap_or_default();
    let summary = if actions.is_empty() {
        "Invalid action payload".into()
    } else {
        summarize_remote_desktop_actions(&actions, true)
    };
    RemoteDesktopAuditEntry {
        chat_session_id: None,
        capture_id: reply["captureId"].as_str().map(str::to_owned),
        actions: netcatty_domain::remote_desktop::sanitize_remote_desktop_actions_for_audit(&actions),
        id: uuid::Uuid::new_v4().to_string(),
        session_id: session.id.clone(),
        protocol: Some(session.protocol.to_lowercase()),
        host_label: Some(session.label.clone()),
        hostname: Some(session.hostname.clone()),
        outcome,
        summary,
        action_count: actions.len(),
        completed_actions: completed,
        duration_ms: Some(duration),
        high_risk_chords: find_high_risk_remote_desktop_actions_from_input(raw)
            .into_iter().map(|hit| hit.chord).collect(),
        error_code: code.map(str::to_owned),
        error: None,
        timestamp_ms: chrono::Utc::now().timestamp_millis() as u64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_audit_redacts_typed_secrets_and_keeps_partial_progress() {
        use crate::chrome::remote_desktop_pane::RemoteDesktopAuditOutcome as Outcome;
        let session = DesktopSession {
            id: "lab".into(), label: "test".into(), hostname: "test.invalid".into(),
            protocol: "RDP".into(), connected: true,
        };
        let raw = json!([{"type":"type","text":"sk-live-secret-token-1234567890"},
                         {"type":"key","key":"Ctrl+Alt+Delete"}]);
        let entry = audit_entry(&session, &json!(raw.to_string()),
            &json!({"code":"USER_PREEMPTED","error":"secret-token"}), 1, 17);
        assert_eq!(entry.outcome, Outcome::Preempted);
        assert_eq!((entry.completed_actions, entry.action_count), (1, 2));
        assert_eq!(entry.high_risk_chords.len(), 1);
        assert!(entry.summary.contains("[REDACTED]"));
        assert!(!format!("{entry:?}").contains("secret-token"));
        let invalid = audit_entry(&session, &json!("bad"), &json!({"code":"INVALID_ACTIONS"}), 0, 0);
        assert_eq!(invalid.outcome, Outcome::Error);
        assert_eq!(invalid.action_count, 0);
    }

    fn environment() -> Value {
        json!({"hosts": [
            {"sessionId": "sess-1", "label": "prod", "hostname": "10.0.0.1", "protocol": "ssh", "connected": true},
            {"sessionId": "desk-1", "label": "win", "hostname": "10.0.0.2", "protocol": "rdp", "connected": true},
            {"sessionId": "desk-2", "label": "vnc", "hostname": "10.0.0.3", "protocol": "vnc", "connected": false}
        ]})
    }

    #[test]
    fn privacy_lock_supersedes_auto_for_reads_and_actions() {
        use crate::chrome::remote_desktop_pane::set_ai_read_blocked;
        let id = "private-desktop-fixture";
        let env = json!({"hosts":[{"sessionId":id,"protocol":"rdp","connected":true}]});
        let args = json!({"sessionId":id});
        set_ai_read_blocked(id, true);
        assert!(resolve_session(&env, &args, false).is_err());
        assert_eq!(resolve_session(&env, &args, true).unwrap_err()["code"], "PRIVACY_LOCK");
        set_ai_read_blocked(id, false);
        assert!(resolve_session(&env, &args, true).is_ok());
    }

    #[test]
    fn cropped_pixels_travel_only_on_the_live_private_channel() {
        let session = resolve_session(&environment(), &json!({"sessionId":"desk-1"}), false).unwrap();
        let frame = gpui_kit::RenderImage::new(vec![image::Frame::new(
            image::RgbaImage::from_pixel(800, 400, image::Rgba([11, 33, 55, 255])),
        )]);
        let crop = parse_crop(&json!({"cropX":100,"cropY":200,"cropWidth":400,"cropHeight":500})).unwrap();
        for current in [true, false] {
            let (sender, rx) = async_channel::bounded(1);
            let delivery = Delivery { sender, current: Box::new(move || current) };
            let meta = encode_capture(&frame, &session, crop, true, false, Some(delivery)).unwrap();
            assert!(meta.to_string().len() < 600);
            assert_eq!(meta["grid"], true);
            if !current {
                assert!(rx.try_recv().is_err());
                assert!(meta["note"].is_string());
                continue;
            }
            let image = rx.try_recv().unwrap();
            assert_eq!(image.session, "desk-1");
            assert_eq!(meta["captureId"], image.capture);
            assert_eq!(meta["byteLength"], image.bytes.len());
            let pixels = image::load_from_memory(&image.bytes).unwrap().into_rgb8();
            assert_eq!(pixels.dimensions(), (320, 200));
            assert!(pixels.get_pixel(0, 0).0 == [55, 33, 11]);
            assert!(pixels.get_pixel(80, 31)[2] > 120);
        }
    }

    #[test]
    fn scope_resolution_follows_the_official_messages() {
        let env = environment();
        assert_eq!(
            resolve_session(&env, &json!({}), false).unwrap_err()["error"],
            json!(AMBIGUOUS_SESSION)
        );
        assert_eq!(
            resolve_session(&env, &json!({"sessionId": "desk-1"}), false)
                .unwrap()
                .id,
            "desk-1"
        );
        assert_eq!(
            resolve_session(&env, &json!({"sessionId": "nope"}), true).unwrap_err()["code"],
            json!("OUT_OF_SCOPE")
        );
        assert_eq!(
            resolve_session(&env, &json!({"sessionId": "sess-1"}), true).unwrap_err()["error"],
            json!("Session \"sess-1\" is not a VNC/RDP remote desktop session. Use terminal_execute for terminal sessions.")
        );
        assert_eq!(
            resolve_session(&env, &json!({"sessionId": "sess-1"}), false).unwrap_err()["error"],
            json!("Session \"sess-1\" is not a VNC/RDP remote desktop session. Use terminal_read_context for terminal sessions.")
        );
        assert_eq!(
            resolve_session(&env, &json!({"sessionId": "desk-2"}), true).unwrap_err()["code"],
            json!("SESSION_DISCONNECTED")
        );
        let single = json!({"hosts": [{"sessionId": "desk-9", "label": "only", "hostname": "h", "protocol": "vnc", "connected": true}]});
        assert_eq!(resolve_session(&single, &json!({}), false).unwrap().id, "desk-9");
        let none = json!({"hosts": [{"sessionId": "sess-1", "protocol": "ssh", "connected": true}]});
        assert_eq!(
            resolve_session(&none, &json!({}), false).unwrap_err()["error"],
            json!(NO_SESSION)
        );
    }

    #[test]
    fn crop_requires_all_four_permille_values() {
        assert!(parse_crop(&json!({})).unwrap().is_none());
        assert_eq!(
            parse_crop(&json!({"cropX": 10, "cropY": 20})).unwrap_err(),
            "cropX, cropY, cropWidth, and cropHeight must be provided together."
        );
        assert_eq!(
            parse_crop(&json!({"cropX": 10, "cropY": 20, "cropWidth": 0, "cropHeight": 30}))
                .unwrap_err(),
            "crop coordinates must be 0-1000 permille, with cropWidth and cropHeight at least 1."
        );
        let crop = parse_crop(&json!({"cropX": 10, "cropY": 20, "cropWidth": 300, "cropHeight": 400}))
            .unwrap()
            .unwrap();
        assert_eq!((crop.x, crop.y, crop.width, crop.height), (10, 20, 300, 400));
    }

    #[test]
    fn flags_quality_and_settle_match_the_official_defaults() {
        assert!(optional_flag(Some(&json!("YES")), false));
        assert!(!optional_flag(Some(&json!("0")), true));
        assert!(optional_flag(None, true));
        assert_eq!(normalize_quality(Some(&json!("high"))), "high");
        assert_eq!(normalize_quality(Some(&json!("standard"))), "standard");
        assert_eq!(normalize_quality(None), "standard");
        assert_eq!(settle_ms(&json!({})), 350);
        assert_eq!(settle_ms(&json!({"settleMs": 5000})), 3000);
        assert_eq!(settle_ms(&json!({"settleMs": -20})), 0);
        assert_eq!(action_count(&json!({"actions": "[{\"type\":\"click\"}]"})), 1);
        assert_eq!(
            action_count(&json!({"actions": "[{\"type\":\"move\"},{\"type\":\"click\"}]"})),
            2
        );
        assert_eq!(action_count(&json!({"actions": [{"type": "click"}]})), 1);
        assert_eq!(action_count(&json!({"actions": "not json"})), 0);
        assert_eq!(action_count(&json!({})), 0);
    }
}
