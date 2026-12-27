use super::ui_test_support::{click, scroll_click, window};
use super::*;
use crate::chrome::settings::{AiSubTab, SettingsTab, SettingsWindowView};
use crate::ui_bridge::UiInputRegistry;
use gpui_kit::test::TestWindowExt;
use netcatty_domain::ai_privacy::AiPrivacyConfig;
use serde_json::{Value, json};

const CIDRS: &str = "settings.ai.privacy.cidrs";
const PATTERNS: &str = "settings.ai.privacy.patterns";

fn settings_file(dir: &std::path::Path) -> Vec<u8> {
    std::fs::read(dir.join("settings.json")).unwrap_or_default()
}

fn stored(dir: &std::path::Path) -> Option<Value> {
    let raw = std::fs::read(dir.join("settings.json")).ok()?;
    let json: Value = serde_json::from_slice(&raw).ok()?;
    json.get("localUi")?.get("netcatty_ai_privacy_v1").cloned()
}

/// Another window writing the same key, the way a second Settings window would.
fn write_externally(dir: &std::path::Path, value: Value) {
    let path = dir.join("settings.json");
    let mut json: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    json["localUi"]["netcatty_ai_privacy_v1"] = value;
    std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
}

fn type_into(ui: &mut VisualTestContext, cidrs: &str, patterns: &str) {
    ui.update(|w, cx| {
        UiInputRegistry::set_value(CIDRS, cidrs, w, cx);
        UiInputRegistry::set_value(PATTERNS, patterns, w, cx);
        w.render_frame(cx);
    });
}

fn privacy_echo(client: &mut std::io::BufReader<std::net::TcpStream>) -> String {
    use std::io::{BufRead, Read, Write};
    let addr = client.get_ref().peer_addr().unwrap();
    let token = netcatty_transport::external_mcp_loopback::shared().bearer_token();

    let send_post = |client: &mut std::io::BufReader<std::net::TcpStream>,
                     sid: Option<&str>,
                     payload: &Value|
     -> (u16, std::collections::HashMap<String, String>, Value) {
        let body = serde_json::to_vec(payload).unwrap();
        let mut raw = format!(
            "POST /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: keep-alive\r\n",
            body.len()
        );
        if let Some(sid) = sid {
            raw.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
        }
        raw.push_str("\r\n");
        client.get_mut().write_all(raw.as_bytes()).unwrap();
        client.get_mut().write_all(&body).unwrap();
        client.get_mut().flush().unwrap();

        let mut status_line = String::new();
        client.read_line(&mut status_line).unwrap();
        let status = status_line
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse::<u16>()
            .unwrap();
        let mut headers = std::collections::HashMap::new();
        let mut content_len = 0usize;
        loop {
            let mut line = String::new();
            client.read_line(&mut line).unwrap();
            let t = line.trim_end_matches(&['\r', '\n'][..]);
            if t.is_empty() {
                break;
            }
            if let Some((k, v)) = t.split_once(':') {
                let key = k.trim().to_ascii_lowercase();
                let val = v.trim().to_string();
                if key == "content-length" {
                    content_len = val.parse().unwrap_or(0);
                }
                headers.insert(key, val);
            }
        }
        let mut resp_body = vec![0u8; content_len];
        if content_len > 0 {
            client.read_exact(&mut resp_body).unwrap();
        }
        let val: Value = serde_json::from_slice(&resp_body).unwrap_or(Value::Null);
        (status, headers, val)
    };

    let (init_status, init_headers, _) = send_post(
        client,
        None,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2025-03-26" }
        }),
    );
    assert_eq!(init_status, 200);
    let sid = init_headers.get("mcp-session-id").unwrap().clone();

    let (call_status, _, response) = send_post(
        client,
        Some(&sid),
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {"name": "echo", "arguments": {"text": "fixture-blue fixture-green"}}
        }),
    );
    assert_eq!(call_status, 200);
    response["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

pub(super) fn ran_in_privacy_child() -> bool {
    const CHILD: &str = "NETCATTY_TEST_ISOLATED_PRIVACY";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                std::thread::current().name().unwrap(),
                "--format",
                "pretty",
            ])
            .env(CHILD, "1")
            .output()
            .unwrap();
        assert!(
            output.status.success() && String::from_utf8_lossy(&output.stdout).contains("1 passed"),
            "{output:?}"
        );
        return true;
    }
    false
}

#[::core::prelude::v1::test]
fn ai_privacy_legacy_and_shared_echo_follow_disk_policy() {
    use netcatty_transport::external_mcp_loopback::shared;
    if ran_in_privacy_child() { return; }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let policy = |pattern: &str| json!({"enabled":true,"redactPrivateIps":false,"cidrs":[],"patterns":[pattern]});
    let open = |dir: &tempfile::TempDir| SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    for dir in [&a, &b] {
        open(dir).update_local_ui("netcatty_ai_external_mcp_redaction_v1", |v: &mut Value| {
            *v = json!(policy("fixture-blue").to_string());
        }).unwrap();
    }
    write_externally(b.path(), policy("fixture-green"));
    open(&a).publish_ai_privacy().unwrap();
    let addr = rt.block_on(shared().start()).unwrap();
    let stream = std::net::TcpStream::connect(addr).unwrap();
    stream.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
    let mut client = std::io::BufReader::new(stream);
    for (dir, expected) in [(&a, "[REDACTED] fixture-green"), (&b, "fixture-blue [REDACTED]"), (&a, "[REDACTED] fixture-green")] {
        open(dir).publish_ai_privacy().unwrap();
        assert_eq!(privacy_echo(&mut client), expected);
    }
    let mut partial = policy("fixture-green");
    partial.as_object_mut().unwrap().remove("enabled");
    for value in [partial.clone(), json!(partial.to_string()), json!("{")] {
        write_externally(b.path(), value);
        assert!(open(&b).publish_ai_privacy().is_err());
        assert_eq!(privacy_echo(&mut client), "[REDACTED]");
    }
    shared().stop();
}

#[::core::prelude::v1::test]
fn external_mcp_reopens_legacy_then_prefers_shared_even_when_invalid() {
    use netcatty_transport::external_mcp_loopback::shared;
    if ran_in_privacy_child() { return; }
    let dir = tempfile::tempdir().unwrap();
    let open = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    let legacy = "netcatty_ai_external_mcp_redaction_v1";
    let key = "netcatty_ai_privacy_v1";
    let old = json!({"enabled":true,"redactPrivateIps":false,"cidrs":["10.2.0.0/16"],"patterns":["fixture-blue"]});
    open().update_local_ui(legacy, |v: &mut Value| *v = Value::String(old.to_string())).unwrap();
    open().publish_ai_privacy().unwrap();
    assert_eq!(serde_json::to_value(shared().privacy()).unwrap(), old);
    let new = json!({"enabled":true,"redactPrivateIps":true,"cidrs":[],"patterns":["fixture-green"]});
    open().update_local_ui(key, |v: &mut Value| *v = new.clone()).unwrap();
    open().publish_ai_privacy().unwrap();
    assert_eq!(serde_json::to_value(shared().privacy()).unwrap(), new);
    open().update_local_ui(key, |v: &mut Value| *v = json!("{")).unwrap();
    assert!(open().publish_ai_privacy().is_err());
    assert_eq!(open().local_ui::<String>(legacy).unwrap(), old.to_string());
}

#[::core::prelude::v1::test]
fn external_mcp_startup_reconciles_mode_and_privacy_before_listening() {
    use netcatty_transport::external_mcp_loopback::shared;
    if ran_in_privacy_child() { return; }
    for (mode, enabled, pattern, expected) in [
        ("persistent", true, "fixture-blue", true),
        ("temporary", true, "fixture-blue", false),
        ("", true, "fixture-blue", false),
        ("unknown", true, "fixture-blue", false),
        ("persistent", false, "fixture-blue", false),
        ("persistent", true, "[", false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let settings = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
        let mut saved = settings();
        saved.update_settings(|s| s.external_mcp_enabled = enabled).unwrap();
        if !mode.is_empty() {
            saved.update_local_ui("netcatty_ai_external_mcp_mode_v1", |m: &mut String| *m = mode.into()).unwrap();
        }
        saved.update_local_ui("netcatty_ai_privacy_v1", |p: &mut AiPrivacyConfig| {
            p.enabled = true;
            p.patterns = vec![pattern.into()];
        }).unwrap();
        if expected {
            let result = saved.restore_external_mcp(|_| {
                assert_eq!(shared().privacy().patterns, ["fixture-blue"]);
                Err("temporary bind failure".into())
            });
            assert_eq!(result.unwrap_err(), "temporary bind failure");
            assert!(!shared().is_running());
            assert!(settings().settings().external_mcp_enabled);
        }
        let (_app, shell, mut ui) = window(dir.path());
        assert_eq!(shared().is_running(), expected, "{mode} {enabled} {pattern}");
        assert_eq!(ui.read(|cx| shell.read(cx).quick_controls.external_mcp_enabled), expected);
        assert_eq!(settings().settings().external_mcp_enabled, expected);
        if expected {
            let stream = std::net::TcpStream::connect(shared().address().unwrap()).unwrap();
            stream.set_read_timeout(Some(std::time::Duration::from_secs(2))).unwrap();
            assert_eq!(privacy_echo(&mut std::io::BufReader::new(stream)), "[REDACTED] fixture-green");
        } else if pattern == "[" {
            ui.update(|w, cx| w.render_frame(cx));
            click(&mut ui, "top-tabs-quick-controls");
            click(&mut ui, "qc-external-mcp-switch");
            assert!(!shared().is_running());
            assert!(!settings().settings().external_mcp_enabled);
            assert!(!ui.read(|cx| shell.read(cx).quick_controls.external_mcp_enabled));
        }
        shared().stop();
    }
}

#[::core::prelude::v1::test]
fn external_mcp_quick_switch_applies_saved_privacy_before_first_echo_and_stops_listening() {
    use netcatty_transport::external_mcp_loopback::shared;
    use std::net::TcpStream;
    use std::time::{Duration, Instant};

    if ran_in_privacy_child() { return; }
    let dir = tempfile::tempdir().unwrap();
    let settings = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    settings().update_local_ui("netcatty_ai_privacy_v1", |policy: &mut AiPrivacyConfig| {
        policy.enabled = true;
        policy.patterns = vec!["fixture-blue".into()];
    }).unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    ui.update(|w, cx| w.render_frame(cx));
    assert!(!shared().is_running());
    click(&mut ui, "top-tabs-quick-controls");
    let mut toggle = |enabled| {
        click(&mut ui, "qc-external-mcp-switch");
        let start = Instant::now();
        while shared().address().is_some() != enabled || shared().is_running() != enabled {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(ui.read(|cx| shell.read(cx).quick_controls.external_mcp_enabled), enabled);
        assert_eq!(settings().settings().external_mcp_enabled, enabled);
    };
    for _ in 0..2 {
        toggle(true);
        let addr = shared().address().unwrap();
        assert!(addr.ip().is_loopback());
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut client = std::io::BufReader::new(stream);
        assert_eq!(privacy_echo(&mut client), "[REDACTED] fixture-green");
        toggle(false);
        let start = Instant::now();
        while TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok() {
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

#[::core::prelude::v1::test]
fn ai_privacy_publishes_only_committed_edits_to_live_and_new_connections() {
    use netcatty_transport::external_mcp_loopback::shared;
    use std::time::Duration;

    if ran_in_privacy_child() { return; }

    let dir = tempfile::tempdir().unwrap();
    let model = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let base = format!("http://{}/v1", model.local_addr().unwrap());
    SettingsRuntime::open_in_dir(dir.path().into())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.providers = vec![json!({
                "id": "privacy-test", "providerId": "openai-compatible", "enabled": true,
                "baseUrl": base, "apiKey": "fixture", "defaultModel": "fixture"
            })];
            s.ai.active_provider_id = Some("privacy-test".into());
            s.ai.active_model_id = Some("fixture".into());
        })
        .unwrap();
    let (app, shell, mut main) = window(dir.path());
    let handle = main.update(|_, cx| crate::tokio_bridge::TokioRuntime::handle(cx));
    assert!(!shared().is_running());
    let addr = handle.block_on(shared().start()).unwrap();
    assert!(addr.ip().is_loopback());
    let connect = |addr| {
        let stream = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(2)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        std::io::BufReader::new(stream)
    };
    let mut live = connect(addr);
    assert_eq!(privacy_echo(&mut live), "fixture-blue fixture-green");
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Tools;
            cx.notify();
        });
        w.render_frame(cx);
    });
    scroll_click(&mut ui, "ai-privacy-configure");
    click(&mut ui, "ai-privacy-enabled");
    type_into(&mut ui, "", "fixture-blue");
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    let blue = "[REDACTED] fixture-green";
    assert_eq!(privacy_echo(&mut live), blue);
    let mut second = connect(addr);
    assert_eq!(privacy_echo(&mut second), blue);
    let saved = settings_file(dir.path());
    scroll_click(&mut ui, "ai-privacy-configure");
    assert_eq!(
        view.read_with(&ui, |v, _| v.state.ai_privacy_base.patterns.clone()),
        ["fixture-blue"]
    );
    type_into(&mut ui, "", "fixture-green");
    click(&mut ui, "ai-privacy-cancel");
    assert_eq!(privacy_echo(&mut live), blue);
    scroll_click(&mut ui, "ai-privacy-configure");
    type_into(&mut ui, "192.0.2.1/33", "fixture-green");
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    ui.update(|w, cx| { w.simulate_next_frame(cx); });
    assert!(view.read_with(&ui, |v, _| v.state.ai_privacy_draft_error.is_some()));
    assert_eq!(privacy_echo(&mut live), blue);
    type_into(&mut ui, "", "fixture-green");
    let lock = dir.path().join("settings.lock");
    std::fs::rename(&lock, dir.path().join("held.lock")).unwrap();
    std::fs::create_dir(&lock).unwrap();
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    ui.update(|w, cx| { w.simulate_next_frame(cx); });
    assert!(view.read_with(&ui, |v, _| {
        v.state
            .ai_privacy_draft_error
            .as_deref()
            .is_some_and(|e| e.contains("lock settings"))
    }));
    assert_eq!(settings_file(dir.path()), saved);
    assert_eq!(privacy_echo(&mut second), blue);
    assert_eq!(privacy_echo(&mut connect(addr)), blue);
    std::fs::remove_dir(&lock).unwrap();
    std::fs::rename(dir.path().join("held.lock"), &lock).unwrap();
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    let green = "fixture-blue [REDACTED]";
    assert_eq!(privacy_echo(&mut live), green);
    assert_eq!(privacy_echo(&mut second), green);
    assert_eq!(privacy_echo(&mut connect(addr)), green);
    assert_eq!(shared().address(), Some(addr));
    assert_eq!(
        stored(dir.path()).unwrap()["patterns"],
        json!(["fixture-green"])
    );
    use crate::chrome::side_panel::ai_chat::{
        command_note, composer_input_key, visible_chat_messages,
    };
    main.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "privacy-local".into(),
                title: "Local".into(),
                kind: WorkTabKind::Local,
                distro: None,
                host_id: None,
                address: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("privacy-local".into());
            s.side_panel_state.open_tool(SidePanelTool::AiCatty);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let key = main.update(|w, cx| {
        let state = shell.read(cx).side_panel_state.ai.clone();
        let key = composer_input_key(&state, &state.terminal_scope);
        UiInputRegistry::focus(&key, w, cx);
        w.input("fixture-green", cx);
        w.press("enter", cx);
        key
    });
    let _ = key;
    model.set_nonblocking(false).unwrap();
    let (mut stream, _) = model.accept().expect("AI Privacy Mode must send redacted turn instead of blocking");
    stream.set_read_timeout(Some(std::time::Duration::from_secs(3))).unwrap();
    let mut buf = vec![0u8; 16384];
    let n = std::io::Read::read(&mut stream, &mut buf).unwrap();
    let wire = String::from_utf8_lossy(&buf[..n]);
    assert!(
        !wire.contains("fixture-green"),
        "secret pattern must be redacted on the wire: {wire}"
    );
    assert!(
        wire.contains("[NC_TERM_1]"),
        "outbound wire must contain reversible alias [NC_TERM_1]: {wire}"
    );
    let body = "data: {\"choices\":[{\"delta\":{\"content\":\"Ack [NC_TERM_1]\"}}]}\n\ndata: [DONE]\n\n";
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        body.len(),
        body
    );
    let _ = std::io::Write::write_all(&mut stream, resp.as_bytes());
    drop(stream);
    main.run_until_parked();
    main.update(|w, cx| {
        let owner = w.window_handle().window_id();
        let state = shell.read(cx).side_panel_state.ai.clone();
        assert!(command_note(owner, &state, cx).is_none());
        assert!(!visible_chat_messages(owner, &state, cx).0.is_empty());
    });
    shared().stop();
    shared().sync_privacy(AiPrivacyConfig::default());
    let (_app, _shell, _main) = window(dir.path());
    assert!(!shared().is_running());
    let restored = handle.block_on(shared().start()).unwrap();
    assert_eq!(privacy_echo(&mut connect(restored)), green);
    shared().stop();
}

#[::core::prelude::v1::test]
fn ai_privacy_dialog_applies_discards_and_reports_a_conflicting_window() {
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Tools;
            cx.notify();
        });
        w.render_frame(cx);
    });

    // Apply commits the trimmed draft in one write and closes the dialog.
    scroll_click(&mut ui, "ai-privacy-configure");
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_open));
    ui.simulate_resize(gpui_kit::size(px(980.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    for (id, key) in [("ai-privacy-cidrs-label", CIDRS), ("ai-privacy-patterns-label", PATTERNS)] {
        click(&mut ui, id);
        ui.update(|w, cx| {
            let state = UiInputRegistry::ensure_textarea(key, "", "", w, cx);
            assert!(state.read(cx).focus_handle(cx).is_focused(w), "{id}");
        });
    }
    ui.simulate_resize(gpui_kit::size(px(980.), px(480.)));
    ui.update(|w, cx| w.render_frame(cx));
    for (key, id) in [
        ("shift-tab", "ai-privacy-cidrs"),
        ("shift-tab", "ai-privacy-private-ips"),
        ("shift-tab", "ai-privacy-enabled"),
        ("tab", "ai-privacy-private-ips"),
        ("tab", "ai-privacy-cidrs"),
        ("tab", "ai-privacy-patterns"),
    ] {
        ui.update(|w, cx| { w.press(key, cx); w.render_frame(cx); });
        let body = ui.debug_bounds("ai-privacy-dialog-body").unwrap();
        let field = ui.debug_bounds(id).unwrap();
        if id == "ai-privacy-patterns" {
            // In a 980 × 480 window Chromium moves the first line to mid-pane.
            // The mock text system may fit the entire scope note on one line,
            // leaving too little content below the caret to center it.
            let end = ui.debug_bounds("ai-privacy-reconnect").unwrap().bottom() + px(24.);
            let centered = (field.top() + px(15.) - body.center().y).abs() < px(2.);
            assert!(centered || (end - body.bottom()).abs() < px(1.), "{field:?} {body:?} end={end:?}");
        }
        assert!(field.top() >= body.top() && field.bottom() <= body.bottom(),
            "{key} {id}: {field:?} outside {body:?}");
    }
    ui.simulate_resize(gpui_kit::size(px(980.), px(720.)));
    ui.update(|w, cx| w.render_frame(cx));
    let grip = ui.debug_bounds("ai-privacy-cidrs-resize").unwrap().center();
    let end = grip + gpui_kit::point(px(0.), px(36.));
    ui.simulate_mouse_down(grip, MouseButton::Left, Default::default());
    ui.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    ui.simulate_mouse_up(end, MouseButton::Left, Default::default());
    ui.update(|w, cx| w.render_frame(cx));
    assert_eq!(ui.debug_bounds("ai-privacy-cidrs").unwrap().size.height, px(98.));
    assert_eq!(ui.debug_bounds("ai-privacy-patterns").unwrap().size.height, px(62.));
    type_into(
        &mut ui,
        "192.0.2.0/24\r\n  2001:db8::/32  \n\n",
        " INTERNAL_[A-Z0-9]+ \n   \nregion-[a-z]+",
    );
    let revision = view.read_with(&ui, |v, _| v.settings_runtime.as_ref().unwrap().revision());
    ui.update(|w, cx| {
        let patterns = UiInputRegistry::ensure_textarea(PATTERNS, "", "", w, cx);
        patterns.read(cx).focus_handle(cx).focus(w, cx);
        w.press("tab", cx); // Cancel
        w.press("tab", cx); // Apply
        w.press("enter", cx);
        assert!(view.read(cx).state.ai_privacy_applying);
        w.press("enter", cx);
        w.press("escape", cx);
        assert!(view.read(cx).state.ai_privacy_open);
    });
    ui.run_until_parked();
    assert_eq!(view.read_with(&ui, |v, _| v.settings_runtime.as_ref().unwrap().revision()), revision + 1);
    let owner = ui.update(|w, _| w.window_handle().window_id());
    let (open, error, draft_enabled, base_cidrs, textarea) = view.read_with(&ui, |view, cx| {
        (
            view.state.ai_privacy_open,
            view.state.ai_privacy_error.clone(),
            view.state.ai_privacy_draft_enabled,
            view.state.ai_privacy_base.cidrs.clone(),
            UiInputRegistry::value(owner, CIDRS, cx),
        )
    });
    let raw = stored(dir.path()).unwrap_or_else(|| {
        panic!(
            "privacy not written: open={open} error={error:?} draft_enabled={draft_enabled} base={base_cidrs:?} textarea={textarea:?}"
        )
    });
    let saved = AiPrivacyConfig::parse(raw).unwrap();
    assert_eq!(saved.cidrs, vec!["192.0.2.0/24", "2001:db8::/32"]);
    assert_eq!(saved.patterns, vec![" INTERNAL_[A-Z0-9]+ ", "region-[a-z]+"]);
    assert!(!view.read_with(&ui, |view, _| view.state.ai_privacy_open));
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_error.is_none()));
    assert!(ui.update(|w, cx| view.read(cx).ai_privacy_opener_focus.is_focused(w)));

    // Cancel drops the draft without touching settings.json.
    scroll_click(&mut ui, "ai-privacy-configure");
    type_into(&mut ui, "10.0.0.0/8", "discarded");
    let before = settings_file(dir.path());
    click(&mut ui, "ai-privacy-cancel");
    assert_eq!(before, settings_file(dir.path()));
    assert!(!view.read_with(&ui, |view, _| view.state.ai_privacy_open));

    // A rejected draft stays open, shows the failure and writes nothing.
    scroll_click(&mut ui, "ai-privacy-configure");
    let reopened = ui.read(|cx| UiInputRegistry::value(owner, CIDRS, cx));
    assert_eq!(reopened.lines().collect::<Vec<_>>(), saved.cidrs);
    assert_eq!(before, settings_file(dir.path()));

    // Hold the busy frame deterministically instead of racing the validation task.
    type_into(&mut ui, "203.0.113.0/24", "must-not-commit");
    ui.update(|w, cx| {
        view.update(cx, |v, cx| { v.state.ai_privacy_applying = true; cx.notify(); });
        w.render_frame(cx);
    });
    click(&mut ui, "ai-privacy-apply");
    ui.simulate_keystrokes("escape");
    ui.run_until_parked();
    assert!(ui.read(|cx| view.read(cx).state.ai_privacy_open && view.read(cx).state.ai_privacy_applying));
    assert_eq!(before, settings_file(dir.path()));
    ui.update(|w, cx| {
        view.update(cx, |v, cx| { v.state.ai_privacy_applying = false; cx.notify(); });
        w.render_frame(cx);
    });
    type_into(&mut ui, "192.0.2.1/33", "");
    let before = settings_file(dir.path());
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    // A late Escape can request confirmation but cannot discard a rejected draft.
    ui.update(|w, cx| {
        w.render_frame(cx);
        w.press("escape", cx);
        assert!(view.read(cx).state.ai_privacy_open);
        assert_eq!(UiInputRegistry::value(owner, CIDRS, cx), "192.0.2.1/33");
        w.simulate_next_frame(cx);
        w.render_frame(cx);
        assert!(view.read(cx).ai_privacy_error_focus.is_focused(w));
        assert!(!view.read(cx).state.ai_privacy_applying);
        assert_eq!(UiInputRegistry::value(owner, CIDRS, cx), "192.0.2.1/33");
        w.press("escape", cx);
        assert!(view.read(cx).state.ai_privacy_open);
        assert_eq!(UiInputRegistry::value(owner, CIDRS, cx), "192.0.2.1/33");
        assert!(view.read(cx).ai_privacy_confirm_discard);
        w.render_frame(cx);
        w.press("escape", cx);
        assert!(!view.read(cx).ai_privacy_confirm_discard);
        assert_eq!(UiInputRegistry::value(owner, CIDRS, cx), "192.0.2.1/33");
        w.render_frame(cx);
        w.press("escape", cx);
        w.render_frame(cx);
        w.press("enter", cx);
        assert!(view.read(cx).state.ai_privacy_open);
        w.render_frame(cx);
        w.press("escape", cx);
        w.render_frame(cx);
        w.press("tab", cx);
        w.press("enter", cx);
        assert!(!view.read(cx).state.ai_privacy_open);
        assert!(view.read(cx).state.ai_privacy_draft_error.is_none());
        assert!(view.read(cx).ai_privacy_opener_focus.is_focused(w));
    });
    assert_eq!(before, settings_file(dir.path()));
    scroll_click(&mut ui, "ai-privacy-configure");
    type_into(&mut ui, "192.0.2.1/33", "");
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    ui.update(|w, cx| { w.simulate_next_frame(cx); });
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_open));
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_draft_error.is_some()));
    ui.update(|w, cx| {
        w.render_frame(cx);
        assert!(view.read(cx).ai_privacy_error_focus.is_focused(w));
        w.press("shift-tab", cx);
        let patterns = UiInputRegistry::ensure_textarea(PATTERNS, "", "", w, cx);
        assert!(patterns.read(cx).focus_handle(cx).is_focused(w));
        w.press("tab", cx);
        w.press("enter", cx);
    });
    assert_eq!(before, settings_file(dir.path()));
    assert!(!view.read_with(&ui, |view, _| view.state.ai_privacy_open));
    scroll_click(&mut ui, "ai-privacy-configure");

    // A second window saving while the draft is dirty blocks Apply and keeps the edits.
    type_into(&mut ui, "10.0.0.0/8", "");
    // Hold validation in flight so input delivery cannot race the completion frame.
    ui.update(|w, cx| {
        view.update(cx, |view, _| view.state.ai_privacy_applying = true);
        w.render_frame(cx);
    });
    click(&mut ui, "ai-privacy-apply");
    ui.update(|w, cx| {
        w.press("escape", cx);
        view.update(cx, |view, _| {
            assert!(view.state.ai_privacy_open && view.state.ai_privacy_applying);
            view.state.ai_privacy_applying = false;
        });
    });
    assert_eq!(before, settings_file(dir.path()));
    write_externally(
        dir.path(),
        json!({"enabled": true, "redactPrivateIps": true, "cidrs": ["203.0.113.0/24"], "patterns": []}),
    );
    ui.update(|w, cx| w.render_frame(cx));
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_conflict));
    let before = settings_file(dir.path());
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_open));
    assert_eq!(before, settings_file(dir.path()));

    // Cancel and reopen loads the settings the other window saved.
    click(&mut ui, "ai-privacy-cancel");
    scroll_click(&mut ui, "ai-privacy-configure");
    let reopened = view.read_with(&ui, |view, _| view.state.ai_privacy_base.clone());
    assert!(reopened.enabled);
    assert_eq!(reopened.cidrs, vec!["203.0.113.0/24"]);
    assert!(!view.read_with(&ui, |view, _| view.state.ai_privacy_conflict));
}

#[::core::prelude::v1::test]
fn ai_privacy_corrupt_saved_value_surfaces_and_can_be_repaired() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("settings.json"),
        serde_json::to_vec(&json!({
            "localUi": {"netcatty_ai_privacy_v1": {"enabled": "no"}},
            "settings": {},
        }))
        .unwrap(),
    )
    .unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Tools;
            cx.notify();
        });
        w.render_frame(cx);
    });
    // The corrupt value is reported instead of silently opting out.
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_error.is_some()));
    let before = settings_file(dir.path());

    // Apply stays available because an error is showing, and repairs the stored value.
    scroll_click(&mut ui, "ai-privacy-configure");
    click(&mut ui, "ai-privacy-cancel");
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_error.is_some()));
    scroll_click(&mut ui, "ai-privacy-configure");
    type_into(&mut ui, "192.0.2.0/24", "");
    click(&mut ui, "ai-privacy-apply");
    ui.run_until_parked();
    let saved = AiPrivacyConfig::parse(stored(dir.path()).expect("privacy written")).unwrap();
    assert_eq!(saved.cidrs, vec!["192.0.2.0/24"]);
    assert!(view.read_with(&ui, |view, _| view.state.ai_privacy_error.is_none()));
    assert_ne!(before, settings_file(dir.path()));
}

#[::core::prelude::v1::test]
fn external_mcp_approval_host_blocks_confirm_write_until_approved_or_denied() {
    use crate::chrome::overlays::{ExternalMcpApprovalDecision, PendingExternalMcpApproval};

    let dir = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(dir.path());
    // Catty sidebar is closed by default; ExternalMcpApprovalsHost must still render.
    let (tx_normal, rx_normal) = async_channel::bounded(1);
    let (tx_bulk, rx_bulk) = async_channel::bounded(1);
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.pending_external_mcp_approvals.push(PendingExternalMcpApproval {
                id: "req-normal".into(),
                tool_name: "terminal_execute".into(),
                arguments_preview: r#"{"command":"ls"}"#.into(),
                target_label: String::new(),
                requires_fresh_approval: false,
                respond: tx_normal,
            });
            s.pending_external_mcp_approvals.push(PendingExternalMcpApproval {
                id: "req-bulk".into(),
                tool_name: "terminal_execute_bulk".into(),
                arguments_preview: r#"{"command":"uptime","sessionIds":["a","b"]}"#.into(),
                target_label: "Bulk fan-out (2 targets, fresh approval required)".into(),
                requires_fresh_approval: true,
                respond: tx_bulk,
            });
            cx.notify();
        });
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("external-mcp-approvals-host").is_some());
    assert!(ui.debug_bounds("ext-mcp-always-req-normal").is_some());
    assert!(
        ui.debug_bounds("ext-mcp-always-req-bulk").is_none(),
        "Always Allow must be hidden for requires_fresh_approval tools"
    );

    click(&mut ui, "ext-mcp-approve-req-normal");
    assert_eq!(rx_normal.try_recv().unwrap(), ExternalMcpApprovalDecision::ApproveOnce);

    click(&mut ui, "ext-mcp-deny-req-bulk");
    assert_eq!(rx_bulk.try_recv().unwrap(), ExternalMcpApprovalDecision::Deny);
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui.debug_bounds("external-mcp-approvals-host").is_none());
}


#[::core::prelude::v1::test]
fn external_mcp_http_dialog_commits_only_valid_changes() {
    use netcatty_transport::external_mcp_loopback::shared;
    if ran_in_privacy_child() { return; }
    let dir = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = window(dir.path());
    let (settings, view) = main.update(|w, cx| {
        shell.update(cx, |shell, cx| shell.open_settings(w, cx));
        let settings = shell.read(cx).settings_window(cx).unwrap();
        let view = settings
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (settings, view)
    });
    let mut ui = VisualTestContext::from_window(settings, &app);
    ui.update(|w, cx| {
        view.update(cx, |view, cx| {
            view.active_tab = SettingsTab::Ai;
            view.state.ai_sub_tab = AiSubTab::Tools;
            cx.notify();
        });
        w.render_frame(cx);
    });
    let saved = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap().http_preferences();
    let port = || std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();
    let occupied = port();
    scroll_click(&mut ui, "ai-external-mcp-enabled");
    assert!(shared().is_running());
    scroll_click(&mut ui, "ai-configure-http");
    click(&mut ui, "ai-http-details");
    click(&mut ui, "ai-http-details");
    let port_draft = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| UiInputRegistry::value(w.window_handle().window_id(), "settings.ai.external-mcp.port", cx))
    };
    ui.update(|w, _| w.activate_window());
    let previous = saved().port;
    click(&mut ui, "ai-http-port-up");
    assert_eq!(port_draft(&mut ui), (previous + 1).to_string());
    assert_eq!(saved().port, previous);
    click(&mut ui, "ai-http-port-down");
    assert_eq!(port_draft(&mut ui), previous.to_string());
    let focused = |ui: &mut VisualTestContext| ui.update(|w, cx| {
        UiInputRegistry::input(w.window_handle().window_id(), "settings.ai.external-mcp.port", cx)
            .unwrap().read(cx).focus_handle(cx).is_focused(w)
    });
    assert!(focused(&mut ui));
    ui.simulate_keystrokes("up");
    ui.run_until_parked();
    assert_eq!(port_draft(&mut ui), (previous + 1).to_string());
    ui.simulate_keystrokes("enter");
    ui.run_until_parked();
    assert!(!focused(&mut ui));
    ui.run_until_parked();
    assert_eq!(saved().port, previous + 1);
    ui.simulate_input("9");
    ui.run_until_parked();
    assert_eq!(port_draft(&mut ui), (previous + 1).to_string());
    assert!(!saved().enabled);
    // Hold the arrow against the maximum without committing each intermediate port.
    let step_up = ui.debug_bounds("ai-http-port-up").unwrap().center();
    ui.update(|w, cx| UiInputRegistry::set_value("settings.ai.external-mcp.port", "65533", w, cx));
    ui.simulate_mouse_down(step_up, MouseButton::Left, Default::default());
    ui.run_until_parked();
    assert_eq!(port_draft(&mut ui), "65534");
    for ms in [500, 50, 50] {
        ui.cx.background_executor.advance_clock(std::time::Duration::from_millis(ms));
        ui.run_until_parked();
        assert_eq!(port_draft(&mut ui), "65535");
    }
    ui.simulate_mouse_up(step_up, MouseButton::Left, Default::default());
    assert_eq!(saved().port, previous + 1);
    assert!(shared().http_address().is_none());
    ui.update(|w, cx| UiInputRegistry::set_value("settings.ai.external-mcp.port", &(previous + 1).to_string(), w, cx));
    // Only exercise drafts while the fixed listener is disabled.
    click(&mut ui, "ai-http-bind");
    for (draft, visible) in [("0.0.0.0", true), ("::", true), ("127.0.0.1", false)] {
        ui.update(|w,cx| {
            UiInputRegistry::set_value("settings.ai.external-mcp.bind", draft, w, cx);
            w.render_frame(cx);
        });
        super::ui_test_support::wait(&mut ui, draft, |ui|
            ui.debug_bounds("settings.ai.external-mcp.host").is_some() == visible);
        assert!(shared().http_address().is_none());
    }
    click(&mut ui, "ai-http-bind");
    let set_port = |ui: &mut VisualTestContext, value: &str| {
        ui.update(|w,cx| {
            UiInputRegistry::set_value("settings.ai.external-mcp.port", value, w, cx);
            w.render_frame(cx);
        });
        click(ui, "ai-mcp-close");
    };
    set_port(&mut ui, "+12345");
    assert_eq!(saved().port, previous + 1);
    set_port(&mut ui, "0");
    assert!(ui.debug_bounds("ai-http-retry").is_none());
    assert!(!saved().enabled);
    let addr = port().local_addr().unwrap();
    set_port(&mut ui, &addr.port().to_string());
    assert_eq!(saved().address().unwrap(),addr);
    assert!(!saved().enabled);
    scroll_click(&mut ui, "ai-configure-http");
    click(&mut ui, "ai-http-enable");
    assert!(saved().enabled);
    assert_eq!(shared().http_address(),Some(addr));
    ui.simulate_resize(gpui_kit::size(px(980.), px(1350.)));
    click(&mut ui, "ai-http-details");
    let before = shared().bearer_token();
    for id in ["http-token-show", "http-env-show", "http-claude-show", "http-json-show"] {
        click(&mut ui, id);
        assert!(ui.debug_bounds(id).is_none());
    }
    click(&mut ui, "http-env-hide");
    click(&mut ui, "ai-mcp-rotate");
    let after = shared().bearer_token();
    assert!(after != before);
    for id in ["http-token-show", "http-env-show", "http-claude-show", "http-json-show"] {
        assert!(ui.debug_bounds(id).is_some());
    }
    click(&mut ui, "code-block-token-copy");
    assert!(ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap()) == after);
    click(&mut ui, "ai-http-details");
    set_port(&mut ui, &occupied.local_addr().unwrap().port().to_string());
    assert_eq!(saved().address().unwrap(),addr);
    assert_eq!(shared().http_address(),Some(addr));
    let retry_addr = occupied.local_addr().unwrap();
    ui.update(|w, cx| {
        assert!(view.read(cx).mcp_focus.http_controls.error.is_focused(w));
        w.press("tab", cx);
        assert!(view.read(cx).mcp_focus.http_controls.retry.is_focused(w));
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(view.read(cx).mcp_focus.http_controls.error.is_focused(w));
    });
    assert_eq!(shared().http_address(), Some(addr));
    drop(occupied);
    click(&mut ui, "ai-http-retry");
    assert!(ui.debug_bounds("ai-http-retry").is_none());
    assert_eq!(shared().http_address(), Some(retry_addr));
    assert_eq!(saved().address().unwrap(), retry_addr);
    click(&mut ui, "ai-mcp-close");
    scroll_click(&mut ui, "ai-configure-http");
    click(&mut ui, "ai-http-enable");
    assert!(!saved().enabled);
    assert_eq!(shared().http_address(),None);
    click(&mut ui, "ai-mcp-close");
    assert!(shared().is_running());
    scroll_click(&mut ui, "ai-configure-behavior");
    let prefs = || SettingsRuntime::open_in_dir(dir.path().into()).unwrap();
    assert!(prefs().mcp_focus());
    assert_eq!(prefs().mcp_alert(),"unfocused");
    click(&mut ui, "ai-mcp-focus");
    assert!(!prefs().mcp_focus());
    click(&mut ui, "ai-mcp-focus");
    assert!(prefs().mcp_focus());
    assert!(!prefs().mcp_silent());
    scroll_click(&mut ui, "ai-mcp-silent");
    assert!(prefs().mcp_silent());
    assert_eq!(prefs().ai_session_idle_minutes(),480);
    let select_all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
    for (field, value) in [("ai-mcp-idle", "12"), ("ai-mcp-session-idle", "2000")] {
        assert_eq!(ui.debug_bounds(field).unwrap().size.height, px(30.));
        click(&mut ui, field);
        ui.update(|w, cx| {
            w.press(select_all, cx);
            w.input(value, cx);
            w.render_frame(cx);
        });
    }
    assert_eq!(prefs().external_mcp_config().idle_timeout_ms, 12 * 60_000);
    assert_eq!(prefs().ai_session_idle_minutes(),1440);
    click(&mut ui, "ai-mcp-close");
    scroll_click(&mut ui, "ai-configure-http");
    click(&mut ui, "ai-http-enable");
    click(&mut ui, "ai-http-details");
    let tick = std::time::Duration::from_secs(3);
    click(&mut ui, "http-token-show");
    let revealed = |ui: &VisualTestContext| view.read_with(ui, |view, _| view.http_secret_visible());
    assert!(revealed(&ui));
    ui.cx.background_executor.advance_clock(tick);
    ui.cx.run_until_parked();
    assert!(revealed(&ui), "quiet refresh must preserve a user reveal on the same listener");
    // A shutdown outside the settings window must invalidate the reveal
    // without needing another click or a manual render.
    shared().stop();
    ui.cx.background_executor.advance_clock(tick);
    ui.cx.run_until_parked();
    assert!(!revealed(&ui), "MCP expiry must invalidate visible credentials");
}
