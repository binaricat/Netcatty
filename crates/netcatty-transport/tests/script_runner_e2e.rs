//! End-to-End Integration Tests for the Real Automation Script Engine, Trigger Engine,
//! Snippet Executor, and Script Recorder.
//!
//! Runs embedded JavaScript automation scripts against:
//! 1. Live `LocalPtyTransport` (macOS/Linux native PTY)
//! 2. Live OrbStack SSH container (`127.0.0.1:22222`, `testuser` / `netcatty-test-pw`)
//! 3. Live `onOutput` trigger firing with ANSI stripping & cooldown debounce
//! 4. Live `ScriptRecorder` recording commands + prompt waits and executing the generated
//!    JS scripts end-to-end!

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use netcatty_transport::local_pty::LocalPtyTransport;
use netcatty_transport::script_runner::{
    execute_snippet, ScriptHostMetadata, ScriptLanguage, ScriptOutputBuffer, ScriptRecorder,
    ScriptRunRequest, ScriptRunStatus, ScriptRunner, ScriptTriggerBinding, ScriptTriggerEngine,
    ScriptTriggerKind, SnippetExecConfig, SnippetMultiLineMode,
};
use netcatty_transport::ssh::{InMemoryHostKeyStore, SshTransport};
use netcatty_transport::traits::TerminalTransport;
use netcatty_transport::types::{
    HostKeyPolicy, LocalPtyConfig, SshAuthMethod, SshConnectConfig, TransportEvent,
};

fn spawn_output_pump(
    transport: &Arc<dyn TerminalTransport>,
    buffer: &Arc<ScriptOutputBuffer>,
) -> tokio::task::JoinHandle<()> {
    let rx = transport.events();
    let buf = Arc::clone(buffer);
    tokio::spawn(async move {
        while let Ok(ev) = rx.recv().await {
            match ev {
                TransportEvent::Output(bytes) => buf.push_bytes(&bytes),
                TransportEvent::Exited(_) => {
                    buf.mark_closed();
                    break;
                }
                _ => {}
            }
        }
    })
}

async fn assert_output_contains(buffer: &ScriptOutputBuffer, expected: &str) {
    // Observe physical PTY output independently of the script's wait cursor.
    tokio::time::timeout(Duration::from_secs(3), async {
        while !buffer.read_tail(65_536).contains(expected) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }).await.expect("expected output from the live shell");
}

fn orbstack_ssh_config() -> SshConnectConfig {
    // The temporary macOS lab supplies a unique loopback port and password.
    let port = std::env::var("NCT_SCRIPT_LAB_PORT")
        .map(|v| v.parse::<u16>().expect("invalid NCT_SCRIPT_LAB_PORT"))
        .unwrap_or(22222);
    SshConnectConfig {
        hostname: "127.0.0.1".into(),
        port,
        username: "testuser".into(),
        auth_method: SshAuthMethod::Password,
        password: Some(
            std::env::var("NCT_SCRIPT_LAB_PASSWORD")
                .unwrap_or_else(|_| "netcatty-test-pw".into()),
        ),
        use_ssh_agent: false,
        host_key_policy: HostKeyPolicy::AcceptAll,
        connect_timeout_secs: 15,
        keepalive_interval_secs: 15,
        keepalive_count_max: 3,
        ..Default::default()
    }
}

#[cfg(windows)]
mod windows_pty;

#[tokio::test]
async fn embedded_js_scripts_on_live_local_pty() {
    #[cfg(windows)]
    let root = tempfile::tempdir().unwrap();
    #[cfg(windows)]
    let pty = windows_pty::launch(root.path()).await;
    #[cfg(not(windows))]
    let pty = LocalPtyTransport::spawn(LocalPtyConfig {
        program: Some("/bin/sh".into()),
        cols: 120,
        rows: 32,
        ..Default::default()
    })
    .expect("spawn local PTY");
    let transport: Arc<dyn TerminalTransport> = Arc::new(pty);
    let buffer = Arc::new(ScriptOutputBuffer::default());
    let _pump = spawn_output_pump(&transport, &buffer);

    let runner = ScriptRunner::default();
    let host = ScriptHostMetadata {
        label: "Local Shell".into(),
        hostname: "localhost".into(),
        username: "local".into(),
        port: 0,
        protocol: "local".into(),
    };

    // 1. Real JavaScript automation script
    // Split the marker so waitFor cannot match the echoed command.
    #[cfg(windows)]
    let command = "Write-Output ('JS_PTY_' + 'MARKER_12345')";
    #[cfg(not(windows))]
    let command = r"printf 'JS_PTY_%s\\n' 'MARKER_12345'";
    let js_source = r#"
        await terminal.sendLine("COMMAND");
        const matched = await terminal.waitFor("JS_PTY_MARKER_12345", 8000);
        await log("JS matched: " + matched + " on " + host.hostname);
        await notify("JS Done", "Matched " + matched);
    "#.replace("COMMAND", command);
    let js_handle = runner
        .start(
            ScriptRunRequest {
                script_id: "js-pty-1".into(),
                script_label: "JS Local PTY Test".into(),
                language: ScriptLanguage::JavaScript,
                source: js_source.into(),
                session_id: transport.session_id().to_string(),
                host: host.clone(),
            },
            Arc::clone(&transport),
            Arc::clone(&buffer),
        )
        .expect("start JS script");
    let js_summary = js_handle.wait().await;
    assert_eq!(
        js_summary.status,
        ScriptRunStatus::Completed,
        "JS script failed: {:?}",
        js_summary.error
    );
    assert!(js_summary
        .logs
        .iter()
        .any(|l| l.message.contains("JS matched: JS_PTY_MARKER_12345 on localhost")));
    assert_eq!(js_summary.notifications.len(), 1);
    assert_eq!(js_summary.notifications[0].title, "JS Done");

    // 2. Real snippet execution (template expansion + LineDelay mode)
    let mut vars = BTreeMap::new();
    vars.insert("token".into(), "SNIPPET_LIVE_OK".into());
    let cancel = CancellationToken::new();
    execute_snippet(
        &transport,
        &SnippetExecConfig {
            command: "echo {{token}}\necho {{second|SNIPPET_LINE_TWO}}".into(),
            variables: vars,
            no_auto_run: false,
            multi_line_mode: SnippetMultiLineMode::LineDelay { delay_ms: 40 },
        },
        &cancel,
    )
    .await
    .expect("execute_snippet");
    let found = buffer
        .wait_for("SNIPPET_LINE_TWO", false, Duration::from_secs(5), &cancel)
        .await
        .expect("snippet second line echoed");
    assert_eq!(found, "SNIPPET_LINE_TWO");

    // 3. Real ScriptRecorder -> execute generated JavaScript script live!
    let mut recorder = ScriptRecorder::new();
    recorder.start(transport.session_id());
    #[cfg(windows)]
    recorder.record_input("Write-Output ('REC_STEP_' + 'ALPHA')\r", false);
    #[cfg(not(windows))]
    recorder.record_input("printf 'REC_STEP_%s\\n' ALPHA\r", false);
    let _steps = recorder.stop();
    let generated_js = recorder.generate_code(ScriptLanguage::JavaScript);
    let rec_handle = runner
        .start(
            ScriptRunRequest {
                script_id: "rec-js".into(),
                script_label: "Recorded JavaScript Script".into(),
                language: ScriptLanguage::JavaScript,
                source: generated_js,
                session_id: transport.session_id().to_string(),
                host,
            },
            Arc::clone(&transport),
            Arc::clone(&buffer),
        )
        .expect("start recorded JS script");
    let rec_summary = rec_handle.wait().await;
    assert_eq!(
        rec_summary.status,
        ScriptRunStatus::Completed,
        "Recorded script failed: {:?}",
        rec_summary.error
    );

    assert_output_contains(&buffer, "REC_STEP_ALPHA").await;
    let _ = transport.close().await;
}

#[tokio::test]
async fn embedded_js_scripts_and_on_output_trigger_on_live_orbstack_ssh() {
    exercise_ssh(orbstack_ssh_config()).await;
}

// The disposable Linux fixture has a second sshd on a guest-only address.
// Run this case only when the fixture explicitly advertises that listener.
#[tokio::test]
#[ignore = "requires the isolated SSH lab with its internal second listener"]
async fn embedded_js_scripts_on_live_orbstack_ssh_via_jump() {
    assert_eq!(std::env::var("NCT_SCRIPT_LAB_JUMP").as_deref(), Ok("1"));
    let jump = orbstack_ssh_config();
    exercise_ssh(SshConnectConfig {
        hostname: "127.0.0.2".into(),
        port: 22,
        jump_chain: vec![jump.clone()],
        ..jump
    }).await;
}

async fn exercise_ssh(config: SshConnectConfig) {
    let store = Arc::new(InMemoryHostKeyStore::new());
    let hostname = config.hostname.clone();
    let port = config.port;
    let ssh = SshTransport::connect(config, store)
        .await
        .expect("SSH connect to local test lab");
    let transport: Arc<dyn TerminalTransport> = Arc::new(ssh);
    let buffer = Arc::new(ScriptOutputBuffer::default());
    let _pump = spawn_output_pump(&transport, &buffer);

    let runner = ScriptRunner::default();
    let host = ScriptHostMetadata {
        label: "OrbStack Test Lab".into(),
        hostname,
        username: "testuser".into(),
        port,
        protocol: "ssh".into(),
    };

    // 1. Live JS script over real SSH (`nct` + `terminal` APIs)
    // Split marker via printf so waitFor only fires after `uname -s` actually ran.
    let js_ssh = r#"
        await nct.screen.sendLine("uname -s && printf 'SSH_JS_%s\\n' 'OK_9911'");
        const m = await nct.screen.waitForRegex(/(?<=ssh_js_)ok_(9)\1(1)\2/i, 10000);
        const out = await terminal.readOutput(4096);
        await log("SSH JS verified: " + m + " linux=" + out.includes("Linux"));
        await notify("SSH JS", "Verified on " + nct.session.hostname);
    "#;
    let h1 = runner
        .start(
            ScriptRunRequest {
                script_id: "ssh-js-1".into(),
                script_label: "SSH JS Verification".into(),
                language: ScriptLanguage::JavaScript,
                source: js_ssh.into(),
                session_id: transport.session_id().to_string(),
                host: host.clone(),
            },
            Arc::clone(&transport),
            Arc::clone(&buffer),
        )
        .expect("start SSH JS");
    let s1 = h1.wait().await;
    assert_eq!(s1.status, ScriptRunStatus::Completed, "SSH JS err: {:?}", s1.error);
    assert!(s1.logs.iter().any(|l| l.message.contains("SSH JS verified: OK_9911 linux=true")));

    // 2. Real `onOutput` trigger firing + cooldown debounce
    let triggers = ScriptTriggerEngine::new();
    triggers
        .register(ScriptTriggerBinding {
            id: "trig-err".into(),
            script_id: "auto-respond".into(),
            script_label: "Auto Respond Trigger".into(),
            language: ScriptLanguage::JavaScript,
            source: r#"
                await terminal.sendLine("printf 'TRIGGER_FIRED_%s\\n' 'ACK'");
                await terminal.waitFor("TRIGGER_FIRED_ACK", 8000);
                await log("Trigger acked");
            "#
            .into(),
            host_id: Some("orbstack".into()),
            kind: ScriptTriggerKind::OnOutput {
                pattern: r"(?<=DEPLOY_)READY_\d+".into(),
            },
            cooldown_ms: 5_000,
            enabled: true,
        })
        .expect("register trigger");

    // Split the marker so the shell echo cannot satisfy the trigger.
    transport
        .write(bytes::Bytes::from_static(b"printf '\\033[32mDEPLOY_READY_%s\\033[0m\\n' '42'\r"))
        .await
        .expect("emit trigger marker over SSH");
    assert_output_contains(&buffer, "DEPLOY_READY_42").await;
    let output = buffer.read_tail(4096);
    let fired1 = triggers.on_output_bytes(
        transport.session_id(),
        Some("orbstack"),
        output.as_bytes(),
        &host,
        &transport,
        &buffer,
        &runner,
    );
    assert_eq!(fired1.len(), 1);
    let trig_summary = fired1[0].wait().await;
    assert_eq!(
        trig_summary.status,
        ScriptRunStatus::Completed,
        "Trigger script failed: {:?}",
        trig_summary.error
    );

    // Immediate second match within 5000ms cooldown -> debounced (0 fired)
    let fired2 = triggers.on_output_bytes(
        transport.session_id(),
        Some("orbstack"),
        b"DEPLOY_READY_99\r\n",
        &host,
        &transport,
        &buffer,
        &runner,
    );
    assert_eq!(fired2.len(), 0);

    // 3. Verify live `stop()` cancels a sleeping script cleanly
    let sleep_handle = runner
        .start(
            ScriptRunRequest {
                script_id: "cancel-me".into(),
                script_label: "Long Sleep".into(),
                language: ScriptLanguage::JavaScript,
                source: "await sleep(60000);".into(),
                session_id: transport.session_id().to_string(),
                host,
            },
            Arc::clone(&transport),
            Arc::clone(&buffer),
        )
        .expect("start long sleep");
    tokio::time::sleep(Duration::from_millis(150)).await;
    sleep_handle.stop();
    let cancelled = sleep_handle.wait().await;
    assert_eq!(cancelled.status, ScriptRunStatus::Failed);
    assert_eq!(cancelled.error.as_deref(), Some("Stopped by user"));

    let _ = transport.close().await;
}

#[tokio::test]
async fn recorded_private_inputs_prompt_again_and_stay_in_the_recorded_session() {
    let transport: Arc<dyn TerminalTransport> = Arc::new(LocalPtyTransport::spawn(LocalPtyConfig {
        program: Some("/bin/sh".into()), ..Default::default()
    }).unwrap());
    let buffer = Arc::new(ScriptOutputBuffer::default());
    let pump = spawn_output_pump(&transport, &buffer);
    let (host, dialogs) = async_channel::bounded(4);
    let runner = ScriptRunner::default().with_prompts(host);
    let mut recorder = ScriptRecorder::new();
    let id = transport.session_id();
    recorder.start(id);
    let prior = recorder.current_recording(id).unwrap();
    recorder.stop();
    recorder.start(id);
    recorder.input_written(prior, b"late-delivery\r", false);
    recorder.input_for_session("another-tab", b"unrelated-tab\r", false);
    recorder.input_for_session(id, b"early-untainted", false);
    recorder.input_for_session(id, b"recorded-private", true);
    recorder.input_for_session(id, b"\r", false);
    let steps = recorder.stop();
    assert_eq!(steps.len(), 2);
    {
        let language = ScriptLanguage::JavaScript;
        let source = recorder.generate_code(language);
        assert!(!source.contains("unrelated-tab") && !source.contains("recorded-private") && !source.contains("early-untainted"));
        let request = ScriptRunRequest {
            script_id: "private-replay".into(), script_label: "Replay".into(), session_id: id.into(),
            language, source, host: ScriptHostMetadata::default(),
        };
        let start = || runner.start(request.clone(), transport.clone(), buffer.clone()).unwrap();
        let receive = || tokio::time::timeout(Duration::from_secs(8), dialogs.recv());
        let handle = start();
        let prompt = receive().await.unwrap().unwrap();
        assert!(prompt.sensitive && prompt.default_value.is_empty());
        let marker = format!("prompt_{}", uuid::Uuid::new_v4().simple());
        prompt.response.send(Some(format!("printf '%s%s\\n' 'result_' '{marker}'"))).await.unwrap();
        let result = tokio::time::timeout(Duration::from_secs(8), handle.wait()).await.unwrap();
        assert_eq!(result.status, ScriptRunStatus::Completed);
        assert_output_contains(&buffer, &format!("result_{marker}")).await;
        assert!(result.logs.iter().all(|line| !line.message.contains(&marker)));
        let cancelled = start();
        receive().await.unwrap().unwrap().response.send(None).await.unwrap();
        // Cancelling an input dialog rejects that request. Only stopping the run
        // itself yields Cancelled (the original scriptBridge reports a script error).
        let result = tokio::time::timeout(Duration::from_secs(5), cancelled.wait()).await.unwrap();
        assert_eq!(result.status, ScriptRunStatus::Failed);
        assert!(result.error.as_deref().is_some_and(|err| err.contains("Dialog cancelled")));
    }
    transport.close().await.unwrap();
    pump.abort();
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn live_sessions_pause_resume_and_disconnect_independently() {
    let runner = ScriptRunner::default();
    let open = || {
        let terminal: Arc<dyn TerminalTransport> = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                program: Some("/bin/sh".into()),
                ..Default::default()
            })
            .unwrap(),
        );
        let output = Arc::new(ScriptOutputBuffer::default());
        let pump = spawn_output_pump(&terminal, &output);
        (terminal, output, pump)
    };
    let (a, first, pump_a) = open();
    let (b, second, pump_b) = open();
    let start = |t: &Arc<dyn TerminalTransport>, buffer: &Arc<ScriptOutputBuffer>, source: &str| {
        runner
            .start(
                ScriptRunRequest {
                    script_id: "multi".into(),
                    script_label: "session".into(),
                    session_id: t.session_id().into(),
                    language: ScriptLanguage::JavaScript,
                    source: source.into(),
                    host: ScriptHostMetadata::default(),
                },
                t.clone(),
                buffer.clone(),
            )
            .unwrap()
    };
    let paused = start(
        &a,
        &first,
        r#"
        await terminal.sendLine("printf 'FIRST_%s\\n' READY");
        await terminal.waitFor("UNBLOCK_A", 15000);
        await terminal.sendLine("printf 'FIRST_%s\\n' FINISHED");
        await terminal.waitFor("FIRST_FINISHED", 6000);
    "#,
    );
    assert_output_contains(&first, "FIRST_READY").await;
    paused.pause();
    a.write(bytes::Bytes::from_static(b"printf 'UNBLOCK_%s\\n' A\r"))
        .await
        .unwrap();
    assert_output_contains(&first, "UNBLOCK_A").await;
    let other = start(
        &b,
        &second,
        r#"
        await nct.screen.sendLine("printf 'SECOND_%s\\n' READY");
        await nct.screen.waitForText("SECOND_READY", 6000);
        await nct.session.disconnect();
    "#,
    );
    let result = tokio::time::timeout(Duration::from_secs(10), other.wait())
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ScriptRunStatus::Completed,
        "{:?}",
        result.error
    );
    assert!(second.is_closed());
    assert!(!first.is_closed());
    assert_eq!(paused.status(), ScriptRunStatus::Paused);
    assert!(!first.read_tail(0).contains("FIRST_FINISHED"));
    assert!(!first.read_tail(0).contains("SECOND_READY"));
    paused.resume();
    let result = tokio::time::timeout(Duration::from_secs(10), paused.wait())
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ScriptRunStatus::Completed,
        "{:?}",
        result.error
    );
    assert_output_contains(&first, "FIRST_FINISHED").await;
    a.close().await.unwrap();
    pump_a.abort();
    pump_b.abort();
}

/// #1960. Keep the painted screen one menu behind the PTY. The simulated
/// bastion responds to a single digit before it consumes the Enter key.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn bastion_menu_and_early_account_prompt_on_local_pty() {
    use netcatty_transport::script_runner::{ScriptScreenSnapshot, ScriptSessionHooks};
    let menu = r#"
        set -e
        stty -echo icrnl
        printf '\033[32m堡垒机\033[0m\n选择资源\n3. 登录\n请输入序号:'
        IFS= read -r -n 1 digit
        test "$digit" = 3
        printf "资源'[Empty]'账户:"
        IFS= read -r tail
        test -z "$tail"
        IFS= read -r account
        test "$account" = testuser
        printf 'Bastion-OK\n'
        IFS= read -r done
    "#;
    let pty = LocalPtyTransport::spawn(LocalPtyConfig {
        program: Some("/bin/bash".into()),
        args: vec!["--noprofile".into(), "--norc".into(), "-c".into(), menu.into()],
        ..Default::default()
    }).unwrap();
    let transport: Arc<dyn TerminalTransport> = Arc::new(pty);
    let buffer = Arc::new(ScriptOutputBuffer::default());
    let _pump = spawn_output_pump(&transport, &buffer);
    assert_output_contains(&buffer, "请输入序号:").await;
    let runner = ScriptRunner::default().with_session_hooks(ScriptSessionHooks {
        get_screen_snapshot: Some(Arc::new(|_| Some(ScriptScreenSnapshot {
            lines: vec!["堡垒机".into(), "选择资源".into(), "    ".into(), "".into()],
            ..Default::default()
        }))),
        ..Default::default()
    });
    let request = ScriptRunRequest {
        script_id: "menu".into(),
        script_label: "Bastion menu".into(),
        language: ScriptLanguage::JavaScript,
        source: r#"
            await nct.screen.waitForRegex("3[.] 登录.*请输入序号:", 3000);
            await nct.screen.sendLine("3");
            await nct.screen.waitForText("资源'[Empty]'账户:", 3000);
            await nct.screen.sendLine("testuser");
            await nct.screen.waitForText("Bastion-OK", 3000);
        "#.into(),
        session_id: transport.session_id().to_string(),
        host: ScriptHostMetadata {
            label: "Bastion".into(),
            hostname: "localhost".into(),
            username: "testuser".into(),
            port: 0,
            protocol: "local".into(),
        },
    };
    let result = runner.start(request, transport.clone(), buffer).unwrap().wait().await;
    let _ = transport.close().await;
    assert_eq!(result.status, ScriptRunStatus::Completed, "{:?}", result.error);
}
