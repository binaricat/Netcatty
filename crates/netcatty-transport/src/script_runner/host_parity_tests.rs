use super::*;

#[cfg(windows)]
#[test]
fn powershell_prompt_is_local_and_requires_a_complete_drive_prompt() {
    for line in [r"PS C:\> ", r"PS d:\Lab A\目录> "] {
        assert_eq!(local_prompt_index(line, true), Some(6));
        assert_eq!(local_prompt_index(line, false), None);
    }
    for line in [
        "output > ", ">> ", "Continue? > ", "PS > ", r"PS C:\Lab>> ",
        r"PS C:\Lab> confirm > ", r"output PS C:\Lab> ", r"PS C:\Lab> input",
        "PS C:\\Lab> \n", r"PS C:\Lab? > ", r"PS C:\Lab>",
    ] {
        assert_eq!(local_prompt_index(line, true), None, "{line:?}");
    }
}

#[tokio::test]
async fn observer_is_per_run_and_blocks_effects_in_the_host() {
    let runner = ScriptRunner::default();
    let transport = Arc::new(DummyTransport::new("guard"));
    let buffer = Arc::new(ScriptOutputBuffer::default());
    buffer.push_bytes(b"visible");
    let source = r#"
        if (await nct.screen.getText() !== 'visible') throw Error('read failed');
        for (const op of [nct.screen.send, nct.screen.sendLine, nct.screen.clear,
          terminal.sendCtrlC, terminal.clearBuffer,nct.session.startLog,nct.session.disconnect]) {
          try { await op('blocked'); throw Error('allowed'); }
          catch(e) { if(!String(e).includes('Observer mode')) throw e; }
        }"#;
    let guarded = runner
        .start_scoped(
            None,
            dummy_request("guard", source),
            transport.clone(),
            buffer.clone(),
            Default::default(),
            true,
        )
        .unwrap();
    let user = runner
        .start(
            dummy_request("guard", "await nct.screen.send('allowed')"),
            transport.clone(),
            buffer.clone(),
        )
        .unwrap();
    let result = guarded.wait().await;
    assert_eq!(
        result.status,
        ScriptRunStatus::Completed,
        "{:?}",
        result.error
    );
    assert_eq!(user.wait().await.status, ScriptRunStatus::Completed);
    assert_eq!(transport.writes.lock().as_slice(), ["allowed"]);
    assert_eq!(buffer.read_tail(0), "visible");
}

#[tokio::test]
async fn concurrent_host_calls_match_their_own_results_and_drop_losing_waits() {
    let runner = ScriptRunner::default();
    let buffer = Arc::new(ScriptOutputBuffer::default());
    let transport = Arc::new(DummyTransport {
        immediate_output: Some(buffer.clone()),
        ..DummyTransport::new("race")
    });
    let source = r#"
       const [text, sent] = await Promise.all([
         nct.screen.waitForText('lab', 500), nct.screen.sendLine('go')
       ]);
       if(text !== 'lab' || sent !== undefined) throw Error('response mix-up');
       const winner = await Promise.race([nct.sleep(30000), nct.sleep(5).then(()=>42)]);
       if(winner!==42) throw Error('wrong winner');"#;
    let handle = runner
        .start(dummy_request("race", source), transport, buffer)
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), handle.wait())
        .await
        .unwrap();
    assert_eq!(
        result.status,
        ScriptRunStatus::Completed,
        "{:?}",
        result.error
    );
}

#[tokio::test]
async fn shell_prompt_timeout_can_skip_and_returns_pattern_indices() {
    let (tx, rx) = async_channel::bounded(2);
    let runner = ScriptRunner::default().with_dialogs(tx);
    let source = "if(await nct.screen.waitForPrompt(10)!==-1) throw Error('skip');";
    let run = runner
        .start(
            dummy_request("skip", source),
            Arc::new(DummyTransport::new("skip")),
            Default::default(),
        )
        .unwrap();
    let req = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(run.status(), ScriptRunStatus::Paused);
    assert!(matches!(
        req.kind,
        ScriptDialogKind::WaitForTimeout { timeout_ms: 10, .. }
    ));
    req.response
        .send(ScriptDialogReply::Submitted(json!("skip")))
        .await
        .unwrap();
    assert_eq!(run.wait().await.status, ScriptRunStatus::Completed);
    for (text, index) in [
        ("root# ", 0),
        ("lab $ ", 1),
        ("mac % ", 4),
        ("dev@host:~$", 5),
    ] {
        let buf = ScriptOutputBuffer::default();
        buf.push_bytes(text.as_bytes());
        assert_eq!(
            buf.wait_for_prompt(Duration::from_millis(20), &CancellationToken::new())
                .await
                .unwrap(),
            index
        );
    }
}

#[tokio::test]
async fn complete_fallback_snapshot_void_actions_and_redacted_logs() {
    let buf = Arc::new(ScriptOutputBuffer::default());
    buf.push_bytes(format!("start{}", "x".repeat(70000)).as_bytes());
    let source = r#"
        if(!(await nct.screen.getText()).startsWith('start')) throw Error('truncated');
        for (const value of [await nct.screen.send('a\r\n'), await nct.sleep(1),
          await nct.screen.sendLine('private',{sensitive:true}),await nct.screen.clear()])
          if(value !== undefined) throw Error('not void');"#;
    let result = ScriptRunner::default()
        .start(
            dummy_request("logs", source),
            Arc::new(DummyTransport::new("logs")),
            buf,
        )
        .unwrap()
        .wait()
        .await;
    assert_eq!(
        result.status,
        ScriptRunStatus::Completed,
        "{:?}",
        result.error
    );
    assert!(result.logs.iter().any(|l| l.message == r"→ a\r\n"));
    assert!(result.logs.iter().any(|l| l.message == "→ [sensitive]"));
    assert!(!result.logs.iter().any(|l| l.message.contains("private")));
}

#[tokio::test]
async fn electron_recording_round_trip_uses_only_portable_calls() {
    // Generated by Electron's scriptCodegen.cjs and also exercised in its worker.
    let source = &include_str!("../../tests/fixtures/electron_recording.js").trim_end().replace("\r\n", "\n")[..];
    let steps = [
        RecordedStep::SendLine {
            value: "echo 就绪".into(),
            sensitive: false,
        },
        RecordedStep::WaitForText {
            value: "/ready/".into(),
            timeout_ms: 5000,
        },
        RecordedStep::SendLine {
            value: "discard-me".into(),
            sensitive: true,
        },
        RecordedStep::WaitForPrompt { timeout_ms: 30000 },
        RecordedStep::Sleep { ms: 1 },
    ];
    assert_eq!(steps_to_code(&steps, ScriptLanguage::JavaScript), source);
    let (tx, rx) = async_channel::bounded(1);
    let runner = ScriptRunner::default().with_dialogs(tx);
    let buffer = Arc::new(ScriptOutputBuffer::default());
    let transport = Arc::new(DummyTransport {
        immediate_output: Some(buffer.clone()),
        ..DummyTransport::new("recorded")
    });
    let handle = runner
        .start(
            dummy_request("recorded", source),
            transport.clone(),
            buffer.clone(),
        )
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while transport.writes.lock().len() < 2 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        buffer.push_bytes(b"/ready/");
        let prompt = rx.recv().await.unwrap();
        assert!(matches!(
            prompt.kind,
            ScriptDialogKind::Prompt {
                sensitive: true,
                ..
            }
        ));
        prompt
            .response
            .send(ScriptDialogReply::Submitted(json!("mock")))
            .await
            .unwrap();
        let result = handle.wait().await;
        assert_eq!(
            result.status,
            ScriptRunStatus::Completed,
            "{:?}",
            result.error
        );
        assert_eq!(
            transport.writes.lock().as_slice(),
            ["echo 就绪", "\r", "mock", "\r"]
        );
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn visible_waits_survive_split_ansi_unicode_and_crlf() {
    let buffer = Arc::new(ScriptOutputBuffer::default());
    for byte in "前\r\n\x1b]0;hidden $ \x1b\\\x1b[32m登录成功\x1b[0m".as_bytes() {
        buffer.push_bytes(&[*byte]);
    }
    assert_eq!(buffer.read_tail(0), "前\n登录成功");
    buffer
        .wait_for(
            "登录成功",
            false,
            Duration::from_millis(100),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
}

#[test]
fn output_trigger_does_not_match_a_split_osc_title() {
    let engine = ScriptTriggerEngine::new();
    engine.bind_output_triggers("s1", vec![output_trigger("marker", "READY")]);
    assert!(observe(&engine, "s1", b"\x1b]0;").is_none());
    assert!(observe(&engine, "s1", b"READY\x07").is_none());
    assert!(observe(&engine, "s1", b"RE\x1b[3").is_none());
    assert!(observe(&engine, "s1", b"1mADY").is_some());
}
