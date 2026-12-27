use super::*;
use crate::chrome::side_panel::ai_chat::{composer_input_key, visible_chat_messages};
use crate::chrome::side_panel::state::AiPermissionMode;
use crate::runtime::terminal_runtime::TerminalLaunchSpec;
use netcatty_transport::LocalPtyConfig;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;

const SESSION: &str = "sess-qis15";

fn call(
    ui: &mut VisualTestContext,
    shell: &Entity<NetcattyShell>,
    name: &str,
    args: Value,
) -> Result<Value, String> {
    let (executor, _) = ui.update(|_, cx| {
        shell
            .read(cx)
            .side_panel_state
            .ai
            .read_tools
            .clone()
            .expect("read tools installed")
            .executor("a".into(), "chat-qis15".into(), CancellationToken::new(), Vec::new(), None)
    });
    let future = executor(name.to_owned(), args);
    let worker = std::thread::spawn(move || futures::executor::block_on(future));
    let deadline = Instant::now() + Duration::from_secs(60);
    while !worker.is_finished() {
        assert!(Instant::now() < deadline, "{name} did not reply");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    worker
        .join()
        .unwrap()
        .map(|text| serde_json::from_str(&text).unwrap())
}

fn wait_until(
    ui: &mut VisualTestContext,
    what: &str,
    mut done: impl FnMut(&mut VisualTestContext) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done(ui) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        ui.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[::core::prelude::v1::test]
fn ai_scripts_run_executes_in_a_live_pty_and_obeys_the_observer_guard() {
    let root = std::env::temp_dir().join(format!("netcatty-ai-scripts-{}", uuid::Uuid::new_v4()));
    let out_dir = tempfile::tempdir().unwrap();
    let written = out_dir.path().join("qis15.txt");
    let queued = out_dir.path().join("qis15-async.txt");
    let blocked = out_dir.path().join("qis15-blocked.txt");
    SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.global_permission_mode = "auto".into();
        })
        .unwrap();
    let write_script = |target: &std::path::Path| {
        format!(
            "await nct.screen.sendLine(\"printf 'qis15-%s' 42 > {p}; echo QIS15-$((40+2))\");\nawait nct.screen.waitForText(\"QIS15-42\", 10000);",
            p = target.display()
        )
    };
    let (test, shell, mut ui) = super::ui_test_support::window(&root);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.snippets = serde_json::from_value(json!([
                {"id":"qis15-write","kind":"script","label":"QIS15 write","command":write_script(&written),"language":"javascript","trigger":"manual"},
                {"id":"qis15-async","kind":"script","label":"QIS15 async","command":write_script(&queued),"language":"javascript","trigger":"manual"},
                {"id":"qis15-blocked","kind":"script","label":"QIS15 blocked","command":format!("await nct.screen.sendLine(\"printf blocked > {}\");", blocked.display()),"language":"javascript","trigger":"manual"},
                {"id":"qis15-read","kind":"script","label":"QIS15 read","command":"await nct.screen.waitForText(\"QIS15-TICK\", 10000);","language":"javascript","trigger":"manual"}
            ])).unwrap();
            vault.replace_payload(payload).unwrap();
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "a".into(),
                kind: WorkTabKind::Local,
                host_id: None,
                address: None,
                distro: None,
                status: SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                "a",
                SESSION,
                "local",
                "localhost",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    program: Some("/bin/bash".into()),
                    args: vec![
                        "--noprofile".into(),
                        "--norc".into(),
                        "-c".into(),
                        "(while :; do printf 'QIS15-TICK\\n'; sleep 0.2; done) & exec /bin/bash --noprofile --norc".into(),
                    ],
                    cols: 120,
                    rows: 24,
                    term: "xterm-256color".into(),
                    session_id: SESSION.into(),
                    ..LocalPtyConfig::default()
                }),
                None,
                TerminalConfig::default(),
                cx,
            );
        })
    });
    wait_until(&mut ui, "the local PTY transport", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_transport(SESSION)
                .is_some()
        })
    });

    let reply = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"qis15-write","sessionId":SESSION,"wait":"true"})).unwrap();
    assert_eq!(reply["ok"], true, "{reply}");
    assert_eq!(reply["status"], "completed", "{reply}");
    assert_eq!(reply["snippetId"], "qis15-write");
    assert_eq!(reply["kind"], "script");
    assert!(!reply["runId"].as_str().unwrap_or_default().is_empty());
    assert_eq!(std::fs::read(&written).unwrap(), b"qis15-42");

    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.side_panel_state.ai.permission_mode = AiPermissionMode::Observer;
        })
    });
    let refused = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"qis15-blocked","sessionId":SESSION,"wait":"true"}));
    let refused = refused.expect_err("observer must refuse an AI script that writes");
    let expected = ui.update(|_, cx| netcatty_ui::i18n::Messages::current(cx).text("scripts.observer.blocked"));
    let refusal: Value = serde_json::from_str(&refused).unwrap();
    assert_eq!(refusal["ok"], false);
    assert_eq!(refusal["error"], expected);
    assert!(!blocked.exists(), "refused script must not reach the PTY");

    let read_only = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"qis15-read","sessionId":SESSION,"wait":true})).unwrap();
    assert_eq!(read_only["status"], "completed", "{read_only}");
    assert_eq!(read_only["ok"], true, "{read_only}");
    assert_eq!(read_only["snippetId"], "qis15-read");
    assert!(!blocked.exists());

    let missing = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"nope","sessionId":SESSION})).expect_err("unknown script");
    assert!(missing.contains("Script \\\"nope\\\" was not found."), "{missing}");
    let outside = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"qis15-read","sessionId":"sess-other"})).expect_err("out of scope");
    assert!(outside.contains("not in the current AI scope"), "{outside}");

    ui.update(|_, cx| {
        shell.update(cx, |s, _| {
            s.side_panel_state.ai.permission_mode = AiPermissionMode::Auto;
        })
    });
    let started = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"qis15-async","sessionId":SESSION})).unwrap();
    assert_eq!(started["ok"], true, "{started}");
    assert!(started.get("status").is_none(), "{started}");
    wait_until(&mut ui, "the async script bytes", |_| {
        std::fs::read(&queued).is_ok_and(|bytes| bytes == b"qis15-42")
    });

    test.quit();
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn closing_a_session_stops_its_running_ai_script() {
    let root = std::env::temp_dir().join(format!("netcatty-ai-close-{}", uuid::Uuid::new_v4()));
    let out_dir = tempfile::tempdir().unwrap();
    let ticks = out_dir.path().join("qis27-close-ticks.txt");
    SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.global_permission_mode = "auto".into();
        })
        .unwrap();
    let (test, shell, mut ui) = super::ui_test_support::window(&root);
    let loop_script = format!(
        "for (let i = 0; i < 60; i++) {{\n  await nct.screen.sendLine(\"echo tick >> {p}\");\n  await nct.screen.waitForText(\"QIS15-TICK\", 10000);\n}}",
        p = ticks.display()
    );
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut payload = vault.payload().clone();
            payload.snippets = serde_json::from_value(json!([
                {"id":"qis27-loop","kind":"script","label":"QIS27 loop","command":loop_script,"language":"javascript","trigger":"manual"},
            ])).unwrap();
            vault.replace_payload(payload).unwrap();
            s.tabs.push(WorkTabItem {
                id: "a".into(),
                title: "a".into(),
                kind: WorkTabKind::Local,
                host_id: None,
                address: None,
                distro: None,
                status: SessionStatus::Connected,
            });
            s.workspace_controller.open_workspace_session(
                "a",
                SESSION,
                "local",
                "localhost",
                TerminalLaunchSpec::Local(LocalPtyConfig {
                    program: Some("/bin/bash".into()),
                    args: vec![
                        "--noprofile".into(),
                        "--norc".into(),
                        "-c".into(),
                        "(while :; do printf 'QIS15-TICK\\n'; sleep 0.2; done) & exec /bin/bash --noprofile --norc".into(),
                    ],
                    cols: 120,
                    rows: 24,
                    term: "xterm-256color".into(),
                    session_id: SESSION.into(),
                    ..LocalPtyConfig::default()
                }),
                None,
                TerminalConfig::default(),
                cx,
            );
        })
    });
    wait_until(&mut ui, "the local PTY transport", |ui| {
        ui.update(|_, cx| {
            shell
                .read(cx)
                .workspace_controller
                .sessions
                .get_transport(SESSION)
                .is_some()
        })
    });

    let started = call(&mut ui, &shell, "scripts_run", json!({"scriptId":"qis27-loop","sessionId":SESSION})).unwrap();
    assert_eq!(started["ok"], true, "{started}");
    wait_until(&mut ui, "the loop to write its first ticks", |_| {
        std::fs::read_to_string(&ticks).is_ok_and(|text| text.lines().count() >= 3)
    });

    ui.update(|_, cx| shell.update(cx, |s, cx| s.close_tab("a", cx)));
    let at_close = std::fs::read_to_string(&ticks).unwrap().lines().count();
    std::thread::sleep(Duration::from_secs(2));
    ui.run_until_parked();
    let after = std::fs::read_to_string(&ticks).unwrap().lines().count();
    assert_eq!(after, at_close, "the script kept writing after its session closed");
    assert!(after < 60, "the loop ran to completion instead of stopping");

    test.quit();
    let _ = std::fs::remove_dir_all(root);
}

#[::core::prelude::v1::test]
fn ai_model_tool_call_through_mock_provider_runs_scripts_runs_list() {
    let Ok(base) = std::env::var("QIS27_MOCK_LLM_BASE_URL") else {
        eprintln!("skipped: QIS27_MOCK_LLM_BASE_URL is not set");
        return;
    };
    let root = std::env::temp_dir().join(format!("netcatty-ai-mock-{}", uuid::Uuid::new_v4()));
    SettingsRuntime::open_in_dir(root.clone())
        .unwrap()
        .update_settings(|s| {
            s.ai.extras.insert("autoLlmTitle".into(), json!(false));
            s.ai.global_permission_mode = "auto".into();
            s.ai.providers = vec![json!({"id":"mock","providerId":"openai-compatible","enabled":true,
                "baseUrl":base,"apiKey":"qis27-test","defaultModel":"gpt-mock","models":["gpt-mock"]})];
            s.ai.active_provider_id = Some("mock".into());
            s.ai.active_model_id = Some("gpt-mock".into());
            s.ai.extras.insert("agentProviderMap".into(), json!({"catty":"mock"}));
            s.ai.extras.insert("agentModelMap".into(), json!({"catty":"gpt-mock"}));
        })
        .unwrap();
    let (test, shell, mut ui) = super::ui_test_support::window(&root);
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.tabs.push(WorkTabItem {
                id: "first".into(),
                title: "first".into(),
                kind: WorkTabKind::Local,
                host_id: None,
                address: None,
                distro: None,
                status: SessionStatus::Disconnected,
            });
            s.set_active_tab_id("first".into());
            s.side_panel_state.open_tool(crate::chrome::side_panel::state::SidePanelTool::AiCatty);
            cx.notify();
        });
    });
    ui.run_until_parked();
    let key = ui.update(|_, cx| {
        composer_input_key(&shell.read(cx).side_panel_state.ai.clone(), "first")
    });
    ui.update(|w, cx| UiInputRegistry::focus(&key, w, cx));
    ui.simulate_input("list script runs");
    super::ui_test_support::click(&mut ui, "ai-send");
    let mut last = Vec::new();
    wait_until(&mut ui, "the mock model's final reply", |ui| {
        ui.update(|window, cx| {
            let (messages, running) = visible_chat_messages(
                window.window_handle().window_id(),
                &shell.read(cx).side_panel_state.ai.clone(),
                cx,
            );
            last = messages.clone();
            !running && messages.last().is_some_and(|m| m == "Listed script runs.")
        })
    });
    eprintln!("QIS27_CHAT_MESSAGES {last:?}");
    test.quit();
    let _ = std::fs::remove_dir_all(root);
}
