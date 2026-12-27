use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    async fn powershell_snapshot_consumes_only_a_live_local_prompt_once() {
        // Same physical rows as powershell_viewport_rows in netcatty-terminal.
        let prompt = "ready\r\nPS C:\\Lab> ";
        for (protocol, live, row, cursor, expected) in [
            ("local", "ready\r\nPS C:\\Lab> \r\n", "PS C:\\Lab>", 2, 0),
            ("local", prompt, "PS D:\\Old>", 1, 0),
            ("local", prompt, "PS C:\\Lab>", 2, 0),
            ("local", "ready\r\nPS D:\\Old> \r\nPS C:\\Lab> ", "PS D:\\Old>", 1, 0),
            ("local", "ready\r\nPS C:\\Lab>", "PS C:\\Lab>", 1, 0),
            ("ssh", prompt, "PS C:\\Lab>", 1, 0),
            ("local", "ready\r\n>> ", ">>", 1, 0),
            ("local", prompt, "PS C:\\Lab>", 1, 1),
            ("local", "ready  \r\nPS C:\\Lab> ", "PS C:\\Lab>", 1, 1),
        ] {
            let transport = Arc::new(DummyTransport::new("snapshot"));
            let buffer = Arc::new(ScriptOutputBuffer::default());
            buffer.push_bytes(live.as_bytes());
            let hooks = ScriptSessionHooks {
                get_screen_snapshot: Some(Arc::new(move |_| Some(ScriptScreenSnapshot {
                    lines: vec!["ready".into(), row.into(), String::new(), String::new()],
                    rows: 4,
                    cols: 80,
                    current_row: cursor,
                }))),
                ..Default::default()
            };
            let mut request = dummy_request("snapshot", r#"
                await nct.screen.waitForPrompt(100);
                await terminal.sendLine('first');
                await nct.screen.waitForPrompt(100);
                await terminal.sendLine('second');
            "#);
            request.host.protocol = protocol.into();
            let result = ScriptRunner::default().with_session_hooks(hooks)
                .start(request, transport.clone(), buffer).unwrap().wait().await;
            assert!(result.error.as_deref().unwrap_or_default().contains("shell prompt timed out"), "{:?}", result.error);
            let writes = transport.writes.lock();
            if expected == 1 {
                assert_eq!(writes.concat(), "first\r", "{live:?}");
            } else {
                assert!(writes.is_empty(), "{protocol} {live:?} {row:?} cursor={cursor}");
            }
        }
    }

    #[test]
    fn prompt_timeout_reports_the_current_step_without_input() {
        let mut activity = ScriptActivity::default();
        for step in [2, 4] {
            activity.begin("terminal.sendLine", &json!({"text": "synthetic-marker"}));
            activity.begin("terminal.waitForPrompt", &json!({}));
            let error = prompt_wait_error(
                TransportError::Timeout("synthetic-marker".into()),
                activity.operations,
            );
            assert!(matches!(error, TransportError::Timeout(message) if message == format!(
                "Step {step}: shell prompt timed out. No later input was sent."
            )));
        }
        assert!(matches!(
            prompt_wait_error(TransportError::Cancelled, activity.operations),
            TransportError::Cancelled
        ));
    }

    /// Enqueue and drain the way the UI flush loop does, returning the first trigger that fires.
    fn observe(engine: &ScriptTriggerEngine, session_id: &str, bytes: &[u8]) -> Option<ScriptTriggerBinding> {
        engine.enqueue_output(session_id, bytes);
        let mut fired = None;
        loop {
            let flush = engine.flush_output(session_id);
            fired = fired.or(flush.binding);
            if !flush.more {
                return fired;
            }
        }
    }

    fn output_trigger(id: &str, pattern: &str) -> ScriptTriggerBinding {
        ScriptTriggerBinding {
            id: id.into(),
            script_id: format!("script-{id}"),
            script_label: id.into(),
            language: ScriptLanguage::JavaScript,
            source: String::new(),
            host_id: None,
            kind: ScriptTriggerKind::OnOutput { pattern: pattern.into() },
            cooldown_ms: 0,
            enabled: true,
        }
    }

    #[test]
    fn observe_output_fires_once_per_new_match_and_skips_alt_screen_and_active_runs() {
        let engine = ScriptTriggerEngine::new();
        engine.bind_output_triggers("s1", vec![output_trigger("deploy", r"DEPLOY_READY_\d+")]);

        let hit = observe(&engine, "s1", b"\x1b[32mDEPLOY_READY_42\x1b[0m\r\n");
        assert_eq!(hit.map(|b| b.script_id), Some("script-deploy".into()));
        assert!(observe(&engine, "s1", b"unrelated\r\n").is_none());

        engine.set_session_run_active("s1", true);
        assert!(observe(&engine, "s1", b"DEPLOY_READY_43\r\n").is_none());
        engine.set_session_run_active("s1", false);

        engine.bind_output_triggers("s1", vec![output_trigger("deploy", r"DEPLOY_READY_\d+")]);
        assert!(observe(&engine, "s1", b"\x1b[?1049h").is_none());
        assert!(observe(&engine, "s1", b"DEPLOY_READY_8\r\n").is_none());
        assert!(observe(&engine, "s1", b"\x1b[?1049l").is_none());
        assert!(observe(&engine, "s1", b"DEPLOY_READY_9\r\n").is_some());
        assert!(observe(&engine, "other", b"DEPLOY_READY_10\r\n").is_none());
    }

    #[test]
    fn observe_output_respects_first_trigger_order_and_skips_invalid_patterns() {
        let engine = ScriptTriggerEngine::new();
        engine.bind_output_triggers(
            "s1",
            vec![
                output_trigger("broken", r"(unclosed"),
                output_trigger("first", r"ALPHA"),
                output_trigger("second", r"ALPHA|BETA"),
            ],
        );
        let hit = observe(&engine, "s1", b"ALPHA\r\n");
        assert_eq!(hit.map(|b| b.id), Some("first".into()));
        let next = observe(&engine, "s1", b"BETA\r\n");
        assert_eq!(next.map(|b| b.id), Some("second".into()));
    }

    #[test]
    fn ansi_stripping_and_prompt_detection() {
        let raw = "\x1b[32muser@host\x1b[0m:\x1b[34m~/app\x1b[0m$ \x1b]0;title\x07";
        let clean = strip_ansi_codes(raw);
        assert_eq!(clean, "user@host:~/app$ ");
        assert!(looks_like_shell_prompt(&clean));
        assert!(!looks_like_shell_prompt("building target 42%..."));
    }

    #[test]
    fn snippet_variable_extraction_and_go_template_preservation() {
        let tmpl = "docker ps --format '{{.Names}}' && kubectl -n {{ns|default}} logs {{pod:api}}";
        let vars = extract_snippet_variables(tmpl);
        assert_eq!(vars.len(), 2);
        assert_eq!(vars[0].name, "ns");
        assert_eq!(vars[0].default_value.as_deref(), Some("default"));
        assert_eq!(vars[1].name, "pod");
        assert_eq!(vars[1].default_value.as_deref(), Some("api"));

        let expanded = expand_snippet_template(tmpl, &BTreeMap::new()).unwrap();
        assert_eq!(
            expanded,
            "docker ps --format '{{.Names}}' && kubectl -n default logs api"
        );
    }

    #[test]
    fn recorder_follows_user_submissions_and_ignores_editor_keys_and_unsent_drafts() {
        let mut rec = ScriptRecorder::default();
        rec.start("one");
        rec.record_input("discard this", false);
        rec.record_input("\x15", false);
        rec.record_input("endsx", false);
        rec.record_input("\x7f", false);
        rec.record_input("\x1b[A", false);
        rec.record_input("\r", false);
        rec.record_input("\x1b[200~two\nlines\x1b[201~\r", false);
        rec.record_input("unfinished", false);
        let steps = rec.stop();
        let commands: Vec<_> = steps.iter().filter_map(|step| {
            if let RecordedStep::SendLine {value, ..}=step {Some(value.as_str())}else{None}
        }).collect();
        assert_eq!(commands, ["ends","two\nlines"]);
        assert_eq!(steps.len(),4);
    }

    #[test]
    fn script_recorder_generates_javascript() {
        let mut rec = ScriptRecorder::new();
        rec.start("sess-1");
        rec.record_input("uname -a\r", false);
        rec.record_input("uptime\r", false);
        let steps = rec.stop();
        assert_eq!(steps.len(), 4);

        let js = rec.generate_code(ScriptLanguage::JavaScript);
        assert!(js.contains("await nct.screen.sendLine(\"uname -a\");"));
        assert!(js.contains("await nct.screen.waitForPrompt(30000);"));
        assert!(js.contains("await nct.screen.sendLine(\"uptime\");"));
    }

    #[test]
    fn script_recorder_enforces_step_byte_limits_and_sleep_gaps() {
        let mut rec = ScriptRecorder::new();
        rec.start("sess-rec");
        let t0 = rec.started_at.unwrap();
        // Gap > 1000ms before SendLine inserts a Sleep step automatically.
        assert_eq!(
            rec.append_step_at(
                RecordedStep::SendLine {
                    value: "ls -la".into(),
                    sensitive: false,
                },
                t0 + 1500
            ),
            RecordingAppendResult::Ok
        );
        assert_eq!(
            rec.steps(),
            &[
                RecordedStep::Sleep { ms: 1500 },
                RecordedStep::SendLine {
                    value: "ls -la".into(),
                    sensitive: false,
                },
            ]
        );

        // Over-budget step (> 2 MiB) stops recording without retaining the oversized step.
        let huge = "x".repeat(MAX_RECORDED_BYTES + 10);
        let outcome = rec.append_step_at(
            RecordedStep::SendLine {
                value: huge,
                sensitive: false,
            },
            t0 + 1600,
        );
        match outcome {
            RecordingAppendResult::LimitReached { error, steps, code } => {
                assert_eq!(error, SCRIPT_RECORDING_LIMIT_ERROR);
                assert_eq!(steps.len(), 2);
                assert!(code.contains("ls -la"));
                assert!(!rec.is_recording());
            }
            other => panic!("expected LimitReached, got {other:?}"),
        }
    }

    struct DummyTransport {
        session_id: String,
        writes: Mutex<Vec<String>>,
        immediate_output: Option<Arc<ScriptOutputBuffer>>,
    }

    impl DummyTransport {
        fn new(session_id: &str) -> Self {
            Self {
                session_id: session_id.to_string(),
                writes: Mutex::new(Vec::new()),
                immediate_output: None,
            }
        }
    }

    #[async_trait::async_trait]
    impl TerminalTransport for DummyTransport {
        fn session_id(&self) -> &str {
            &self.session_id
        }
        fn events(&self) -> async_channel::Receiver<crate::types::TransportEvent> {
            let (_tx, rx) = async_channel::bounded(1);
            rx
        }
        async fn write(&self, data: Bytes) -> Result<(), TransportError> {
            self.writes
                .lock()
                .push(String::from_utf8_lossy(&data).into_owned());
            if let Some(buf) = &self.immediate_output {
                if self.session_id == "bastion" && data.as_ref() == b"3" {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                    buf.push_bytes("\r\n资源'[Empty]'".as_bytes());
                    buf.push_bytes("账户:".as_bytes());
                }
                if data.contains(&b'\r') || data.contains(&b'\n') {
                    buf.push_bytes(b"lab ");
                    buf.push_bytes(b"$ ");
                }
            }
            Ok(())
        }
        async fn resize(&self, _cols: u16, _rows: u16) -> Result<(), TransportError> {
            Ok(())
        }
        async fn interrupt(&self) -> Result<(), TransportError> {
            Ok(())
        }
        async fn exec_one_shot(
            &self,
            _command: &str,
        ) -> Result<crate::types::ExecOutput, TransportError> {
            Err(TransportError::Unsupported("dummy".into()))
        }
        async fn close(&self) -> Result<(), TransportError> {
            Ok(())
        }
    }

    fn dummy_request(session_id: &str, source: &str) -> ScriptRunRequest {
        ScriptRunRequest {
            script_id: "s1".into(),
            script_label: "test".into(),
            language: ScriptLanguage::JavaScript,
            source: source.into(),
            session_id: session_id.into(),
            host: ScriptHostMetadata {
                label: "prod".into(),
                hostname: "10.0.0.1".into(),
                username: "deploy".into(),
                port: 22,
                protocol: "ssh".into(),
            },
        }
    }

    #[tokio::test]
    async fn script_runner_validates_run_id_serializes_per_session_and_cancels_queued() {
        let runner = ScriptRunner::default();
        let transport: Arc<dyn TerminalTransport> = Arc::new(DummyTransport::new("sess-q"));
        let buf = Arc::new(ScriptOutputBuffer::default());

        // Caller runId validation: empty and >128 chars rejected.
        assert!(runner
            .start_with_run_id(
                Some("   ".into()),
                dummy_request("sess-q", "await nct.sleep(10);"),
                transport.clone(),
                buf.clone()
            )
            .is_err());
        assert!(runner
            .start_with_run_id(
                Some("a".repeat(129)),
                dummy_request("sess-q", "await nct.sleep(10);"),
                transport.clone(),
                buf.clone()
            )
            .is_err());

        // Start run-1 that sleeps 250ms, then queue run-2 and run-3 on the same session.
        let r1 = runner
            .start_with_run_id(
                Some("run-1".into()),
                dummy_request(
                    "sess-q",
                    "await nct.screen.sendLine('first'); await nct.sleep(250);",
                ),
                transport.clone(),
                buf.clone(),
            )
            .unwrap();
        // Duplicate runId rejected.
        assert!(runner
            .start_with_run_id(
                Some("run-1".into()),
                dummy_request("sess-q", "await nct.sleep(10);"),
                transport.clone(),
                buf.clone()
            )
            .is_err());

        let r2 = runner
            .start_with_run_id(
                Some("run-2".into()),
                dummy_request("sess-q", "await nct.screen.sendLine('second');"),
                transport.clone(),
                buf.clone(),
            )
            .unwrap();
        let r3 = runner
            .start_with_run_id(
                Some("run-3".into()),
                dummy_request("sess-q", "await nct.screen.sendLine('third');"),
                transport.clone(),
                buf.clone(),
            )
            .unwrap();

        // Cancel queued run-2 without disrupting active run-1 or queued run-3.
        assert!(runner.stop_run("run-2"));
        let s2 = r2.wait().await;
        assert_eq!(s2.status, ScriptRunStatus::Failed);
        assert_eq!(s2.error.as_deref(), Some("Stopped by user"));

        let s1 = r1.wait().await;
        let s3 = r3.wait().await;
        assert_eq!(s1.status, ScriptRunStatus::Completed);
        assert_eq!(s3.status, ScriptRunStatus::Completed);
        // FIFO order: run-1 started & finished before run-3 finished.
        assert!(s1.ended_at.unwrap() <= s3.ended_at.unwrap());
    }

    #[tokio::test]
    async fn confirm_false_continues_but_dismissal_raises() {
        let language = ScriptLanguage::JavaScript;
        let source = r#"
                if (await nct.dialog.confirm('decline') !== false) throw Error('expected false');
                await terminal.sendLine('continued');
                await nct.dialog.confirm('dismiss');
                await terminal.sendLine('unexpected');
            "#;
        let (tx, rx) = async_channel::bounded::<ScriptDialogRequest>(1);
        let runner = ScriptRunner::default()
            .with_dialogs(tx);
        let transport = Arc::new(DummyTransport::new("confirm"));
        let responder = tokio::spawn(async move {
            for (message, reply) in [
                ("decline", ScriptDialogReply::Submitted(Value::Bool(false))),
                ("dismiss", ScriptDialogReply::Cancelled),
            ] {
                let request = rx.recv().await.unwrap();
                assert_eq!(request.kind, ScriptDialogKind::Confirm);
                assert_eq!(request.message, message);
                request.response.send(reply).await.unwrap();
            }
        });
        let mut request = dummy_request("confirm", source);
        request.language = language;
        let handle = runner.start(request, transport.clone(), Arc::default()).unwrap();
        let summary = handle.wait().await;
        assert_eq!(summary.status, ScriptRunStatus::Failed);
        assert!(summary.error.as_deref().is_some_and(|e| e.contains("Dialog cancelled")),
            "unexpected script error: {:?}", summary.error);
        responder.await.unwrap();
        let writes = transport.writes.lock();
        assert_eq!(writes.as_slice(), ["continued", "\r"]);
    }

    #[tokio::test]
    async fn bastion_waits_for_unpainted_menu_and_prompt_before_enter() {
        let buf = Arc::new(ScriptOutputBuffer::default());
        buf.push_bytes("堡垒机\r\n选择资源\r\n3. 登录\r\n请输入序号:".as_bytes());
        let transport = Arc::new(DummyTransport {
            immediate_output: Some(buf.clone()),
            ..DummyTransport::new("bastion")
        });
        let hooks = ScriptSessionHooks {
            get_screen_snapshot: Some(Arc::new(|_| Some(ScriptScreenSnapshot {
                lines: vec!["堡垒机".into(), "选择资源".into(), "    ".into(), "".into()],
                ..Default::default()
            }))),
            ..Default::default()
        };
        let source = r#"
            await nct.screen.waitForRegex("3[.] 登录.*请输入序号:", 500);
            await nct.screen.sendLine("3");
            await nct.screen.waitForText("资源'[Empty]'账户:", 500);
            await nct.screen.sendLine("zxadmin");
        "#;
        let result = ScriptRunner::default().with_session_hooks(hooks)
            .start(dummy_request("bastion", source), transport.clone(), buf)
            .unwrap().wait().await;
        assert_eq!(result.status, ScriptRunStatus::Completed, "{:?}", result.error);
        assert_eq!(&*transport.writes.lock(), &["3", "\r", "zxadmin", "\r"]);
    }

    #[tokio::test]
    async fn prompt_timeout_keeps_split_response_during_write() {
        let buf = Arc::new(ScriptOutputBuffer::default());
        buf.push_bytes(b"idle $ ");
        let transport = Arc::new(DummyTransport {
            immediate_output: Some(buf.clone()),
            ..DummyTransport::new("fast")
        });
        let source = r#"
            await terminal.sendLine('first');
            const prompt = await terminal.waitForPrompt(100);
            if (prompt !== 1) throw Error('wrong prompt');
            await terminal.sendLine('last');
        "#;
        let runner = ScriptRunner::default();
        let handle = runner.start(dummy_request("fast", source), transport.clone(), buf).unwrap();
        assert_eq!(handle.wait().await.status, ScriptRunStatus::Completed);
        assert_eq!(transport.writes.lock().as_slice(), ["first", "\r", "last", "\r"]);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn non_prompts_never_release_the_next_recorded_command() {
        for (protocol, text) in [
            ("local", "value > "),
            ("local", ">> "),
            ("local", "Continue? [Y/N] > "),
            ("local", "PS C:\\Lab> \n"),
            ("ssh", r"PS C:\Lab> "),
        ] {
            let transport = Arc::new(DummyTransport::new("guard"));
            let buffer = Arc::new(ScriptOutputBuffer::default());
            buffer.push_bytes(text.as_bytes());
            let mut request = dummy_request("guard",
                "await terminal.waitForPrompt(30); await terminal.sendLine('next');");
            request.host.protocol = protocol.into();
            let run = ScriptRunner::default().start(request, transport.clone(), buffer).unwrap();
            let result = run.wait().await;
            assert!(result.error.as_deref().unwrap_or_default().contains("shell prompt timed out"));
            assert!(transport.writes.lock().is_empty(), "{text:?}");
        }
    }

    #[tokio::test]
    async fn prompt_timeout_retries_only_the_wait() {
        for reply in [ScriptDialogReply::Cancelled, ScriptDialogReply::Submitted(json!("abort")), ScriptDialogReply::Submitted(json!("retry"))] {
            let (tx, rx) = async_channel::bounded(1);
            let runner = ScriptRunner::default().with_dialogs(tx);
            let transport = Arc::new(DummyTransport::new("wait"));
            let buf = Arc::new(ScriptOutputBuffer::default());
            buf.push_bytes(b"idle $ ");
            let source = "await terminal.sendLine('first'); await terminal.waitForPrompt(20); await terminal.sendLine('last');";
            let handle = runner.start(dummy_request("wait", source), transport.clone(), buf.clone()).unwrap();
            let next = || tokio::time::timeout(Duration::from_secs(5), rx.recv());
            let first = next().await.unwrap().unwrap();
            assert!(matches!(first.kind, ScriptDialogKind::WaitForTimeout{timeout_ms:20,..}));
            first.response.send(ScriptDialogReply::Submitted(json!("retry"))).await.unwrap();
            let second = next().await.unwrap().unwrap();
            assert_eq!(first.message, second.message);
            buf.push_bytes(b"lab $ ");
            tokio::task::yield_now().await;
            assert_eq!(transport.writes.lock().as_slice(), ["first", "\r"]);
            let resume = matches!(&reply, ScriptDialogReply::Submitted(v) if v=="retry");
            second.response.send(reply).await.unwrap();
            let summary = tokio::time::timeout(Duration::from_secs(5), handle.wait()).await.unwrap();
            assert_eq!(summary.status == ScriptRunStatus::Completed, resume);
            let writes = transport.writes.lock();
            if resume {
                assert_eq!(writes.as_slice(), ["first", "\r", "last", "\r"]);
            } else {
                assert_eq!(writes.as_slice(), ["first", "\r"]);
            }
        }
    }

    #[tokio::test]
    async fn script_runner_dialogs_and_live_session_meta_and_top_level_sleep() {
        let (dlg_tx, dlg_rx) = async_channel::bounded::<ScriptDialogRequest>(16);
        let runner = ScriptRunner::default().with_dialogs(dlg_tx);
        let transport_impl = Arc::new(DummyTransport::new("sess-dlg"));
        let transport: Arc<dyn TerminalTransport> = transport_impl.clone();
        let buf = Arc::new(ScriptOutputBuffer::default());

        let responder = tokio::spawn(async move {
            while let Ok(req) = dlg_rx.recv().await {
                let reply = match req.kind {
                    ScriptDialogKind::Alert => ScriptDialogReply::Submitted(Value::Null),
                    ScriptDialogKind::Confirm => ScriptDialogReply::Submitted(Value::Bool(true)),
                    ScriptDialogKind::Prompt { .. } => {
                        ScriptDialogReply::Submitted(Value::String("alice".into()))
                    }
                    ScriptDialogKind::Form { .. } => {
                        ScriptDialogReply::Submitted(json!({ "env": "staging" }))
                    }
                    ScriptDialogKind::WaitForTimeout { .. } => {
                        ScriptDialogReply::Submitted(Value::String("continue".into()))
                    }
                };
                let _ = req.response.send(reply).await;
            }
        });

        let js = r#"
          await nct.dialog.alert("hello");
          const ok = await nct.dialog.confirm("proceed?");
          const user = await nct.dialog.prompt("user?", "bob");
          const form = await nct.dialog.form("Deploy", [{ type: "textarea", name: "env", label: "Env" }]);
          const meta = await nct.session.getMeta();
          await nct.sleep(5);
          await nct.screen.sendLine(`${ok}:${user}:${form.env}:${meta.connected}:${meta.hostname}`);
        "#;
        let handle = runner
            .start(dummy_request("sess-dlg", js), transport.clone(), buf.clone())
            .unwrap();
        let summary = handle.wait().await;
        assert_eq!(summary.status, ScriptRunStatus::Completed, "err={:?}", summary.error);
        let writes = transport_impl.writes.lock().clone();
        assert!(
            writes.iter().any(|w| w.contains("true:alice:staging:true:10.0.0.1")),
            "writes={writes:?}"
        );
        responder.abort();

        // Cancelled dialog fails the script with "Dialog cancelled".
        let (cancel_tx, cancel_rx) = async_channel::bounded::<ScriptDialogRequest>(4);
        let cancel_runner = ScriptRunner::default().with_dialogs(cancel_tx);
        let cancel_task = tokio::spawn(async move {
            if let Ok(req) = cancel_rx.recv().await {
                let _ = req.response.send(ScriptDialogReply::Cancelled).await;
            }
        });
        let h_cancel = cancel_runner
            .start(
                dummy_request("sess-dlg", "await nct.dialog.confirm('cancel me');"),
                transport.clone(),
                buf.clone(),
            )
            .unwrap();
        let s_cancel = h_cancel.wait().await;
        assert_eq!(s_cancel.status, ScriptRunStatus::Failed);
        assert!(
            s_cancel
                .error
                .as_deref()
                .is_some_and(|e| e.contains("Dialog cancelled")),
            "err={:?}",
            s_cancel.error
        );
        cancel_task.abort();
    }

    #[tokio::test]
    async fn send_with_cr_advances_prompt_floor_for_wait_for_prompt() {
        let buf = Arc::new(ScriptOutputBuffer::default());
        buf.push_bytes(b"user@host:~$ ");
        let transport: Arc<dyn TerminalTransport> = Arc::new(DummyTransport::new("sess-cr"));
        let script = r#"
            await terminal.send("ls\r");
            await terminal.waitForPrompt(2000);
        "#;
        let runner = ScriptRunner::default();
        let handle = runner
            .start(dummy_request("sess-cr", script), transport.clone(), buf.clone())
            .unwrap();
        let wait_task = tokio::spawn(async move { handle.wait().await });
        tokio::time::sleep(Duration::from_millis(80)).await;
        // Must still be waiting because send("ls\r") advanced the prompt floor.
        assert!(
            !wait_task.is_finished(),
            "waitForPrompt must not match stale pre-send prompt"
        );
        buf.push_bytes(b"file1\r\nuser@host:~$ ");
        let snap = tokio::time::timeout(Duration::from_secs(5), wait_task)
            .await
            .expect("script completed after fresh prompt")
            .unwrap();
        assert_eq!(snap.status, ScriptRunStatus::Completed, "err={:?}", snap.error);
    }

    #[tokio::test]
    async fn wait_for_text_is_strictly_literal_on_regex_metacharacters() {
        let buf = ScriptOutputBuffer::default();
        buf.push_bytes(b"axxxb\r\n");
        let cancel = CancellationToken::new();
        let err = buf
            .wait_for("a.*b", false, Duration::from_millis(80), &cancel)
            .await
            .unwrap_err();
        assert!(matches!(err, TransportError::Timeout(_)), "unexpected {err:?}");
        buf.push_bytes(b"literal a.*b here\r\n");
        let matched = buf
            .wait_for("a.*b", false, Duration::from_millis(200), &cancel)
            .await
            .unwrap();
        assert_eq!(matched, "a.*b");
    }

    #[test]
    fn script_recorder_flush_pending_input_enforces_max_recorded_bytes() {
        let mut rec = ScriptRecorder::new();
        rec.start("sess-limit");
        let gen = rec.current_recording("sess-limit").unwrap();
        let big = format!("{}\r", "x".repeat(300 * 1024));
        for _ in 0..10 {
            rec.input_written(gen, big.as_bytes(), false);
        }
        assert!(rec.total_bytes() <= MAX_RECORDED_BYTES);
        assert!(!rec.is_recording(), "exceeding MAX_RECORDED_BYTES must stop recording");
    }

    #[test]
    fn script_recorder_flush_pending_input_emits_sleep_for_pauses_over_1s() {
        let mut rec = ScriptRecorder::new();
        rec.start("sess-sleep");
        let t0 = rec.started_at.unwrap();
        rec.record_input("echo first", false);
        rec.flush_pending_input_at(t0 + 500); // 500ms gap -> no Sleep
        rec.record_input("echo second", false);
        rec.flush_pending_input_at(t0 + 2_200); // 1700ms gap -> Sleep { ms: 1700 }
        let steps = rec.stop();
        assert_eq!(
            steps,
            vec![
                RecordedStep::SendLine {
                    value: "echo first".into(),
                    sensitive: false,
                },
                RecordedStep::WaitForPrompt { timeout_ms: 30_000 },
                RecordedStep::Sleep { ms: 1_700 },
                RecordedStep::SendLine {
                    value: "echo second".into(),
                    sensitive: false,
                },
                RecordedStep::WaitForPrompt { timeout_ms: 30_000 },
            ]
        );
    }

    #[tokio::test]
    async fn embedded_js_supports_advanced_regex_and_has_no_node_globals() {
        let buffer = Arc::new(ScriptOutputBuffer::default());
        buffer.push_bytes("🌐账户:alice-alice!\nOK:42; next".as_bytes());
        let source = r#"(async () => {
            if (typeof process !== "undefined" || typeof require !== "undefined") throw Error("Node globals");
            const result = await nct.screen.waitForRegex(/(?<=账户:)(?<id>\w+)-\k<id>(?=!)/u, 300);
            if (result !== "alice-alice") throw Error(result);
            await nct.screen.waitForText("!", 300);
            const i = await nct.screen.waitForAny([/fail/, /(?<!NOT)OK:(\d+)(?!\d)/], 300);
            if (i !== 1) throw Error("wrong branch");
            await nct.screen.waitFor(/; (?=next)/, 300);
            await nct.log("advanced match");
        })();"#;
        let result = ScriptRunner::default()
            .start(dummy_request("js", source), Arc::new(DummyTransport::new("js")), buffer)
            .unwrap().wait().await;
        assert_eq!(result.status, ScriptRunStatus::Completed, "{:?}", result.error);
        assert!(result.logs.iter().any(|entry| entry.message == "advanced match"));
    }

    #[test]
    fn output_trigger_uses_ecmascript_backreferences_and_lookaround() {
        let engine = ScriptTriggerEngine::new();
        engine.bind_output_triggers("s1", vec![output_trigger("pair", r"(?<=tag:)(\w+)-\1(?=!)")]);
        assert!(observe(&engine, "s1", "🌐tag:ab-cd!\ntag:ab-".as_bytes()).is_none());
        assert!(observe(&engine, "s1", b"ab!").is_some());
        assert!(observe(&engine, "s1", b" unrelated").is_none());
    }

    #[tokio::test]
    async fn cancelling_cpu_bound_js_releases_the_session_queue() {
        let runner = ScriptRunner::default();
        let transport = Arc::new(DummyTransport::new("loop"));
        let start = |source| runner.start(dummy_request("loop", source), transport.clone(), Arc::default()).unwrap();
        let spinning = start("await nct.log('started'); while (true) {}");
        tokio::time::sleep(Duration::from_millis(50)).await;
        let next = start("await nct.log('next');");
        spinning.stop();
        let result = tokio::time::timeout(Duration::from_secs(2), next.wait()).await.unwrap();
        assert_eq!(result.status, ScriptRunStatus::Completed);
    }

    #[tokio::test]
    async fn quickjs_limits_and_progress_do_not_require_node() {
        let runner = ScriptRunner::default();
        let start = |source| runner.start(
            dummy_request("limits", source),
            Arc::new(DummyTransport::new("limits")),
            Arc::default(),
        ).unwrap();
        let progress = start(r#"
            nct.progress.start("work", 1000);
            for (let i = 0; i < 400; ++i) nct.progress.step();
            for (let i = 0; i < 250; ++i) nct.log(String(i));
            await nct.sleep(1);
        "#);
        assert_eq!(progress.wait().await.status, ScriptRunStatus::Completed);
        assert_eq!(progress.activity().progress.unwrap().current, 400.);
        for (source, message) in [
            ("for (let i=0; i<513; ++i) console.log(i);", "512 log notification limit"),
            ("for (let i=0; i<129; ++i) nct.sleep(1);", "128 pending host request limit"),
            ("while (true) {}", "time limit exceeded"),
            ("def main(): pass", "SyntaxError"),
        ] {
            let result = start(source).wait().await;
            assert_eq!(result.status, ScriptRunStatus::Failed);
            assert!(result.error.as_deref().is_some_and(|e| e.contains(message)), "{:?}", result.error);
        }
    }

    #[tokio::test]
    async fn electron_wait_patterns_preserve_flags_and_literal_text() {
        let buf = Arc::new(ScriptOutputBuffer::default());
        buf.push_bytes(b"Password:\nREADY\nstart\nend\n/path/A\nLogin\nONE\nTWO\n/foo/i\n");
        let source = r#"
            const s = nct.screen;
            if (await s.waitForRegex(/password:/i, 500) !== "Password:") throw Error("i");
            await s.waitFor(/^ready$/im, 500);
            await s.waitForRegex("start.*end", 500);
            if (await s.waitForAny(["none", /\/path\/a/i], 500) !== 1) throw Error("any");
            await s.waitFor("/login/i", 500);
            await s.waitForRegex("/one.*two/i", 500);
            await s.waitForText("/foo/i", 500);
        "#;
        let result = ScriptRunner::default()
            .start(dummy_request("regex", source), Arc::new(DummyTransport::new("regex")), buf)
            .unwrap()
            .wait()
            .await;
        assert_eq!(result.status, ScriptRunStatus::Completed, "{:?}", result.error);
    }

    #[tokio::test]
    async fn rpc_updates_screen_and_connection_without_explicit_get_text() {
        let language = ScriptLanguage::JavaScript;
        let source = r#"
                if (!nct.session.connected || nct.screen.cols !== 80) throw Error("boot");
                await nct.sleep(5);
                if (nct.screen.cols !== 132 || nct.screen.rows !== 40 ||
                    nct.screen.currentRow !== 7) throw Error("stale screen");
                await nct.session.disconnect();
                if (nct.session.connected) throw Error("stale connection");
            "#;
        let boot = AtomicBool::new(true);
        let hooks = ScriptSessionHooks {
            get_screen_snapshot: Some(Arc::new(move |_| {
                let initial = boot.swap(false, Ordering::SeqCst);
                Some(ScriptScreenSnapshot {
                    cols: if initial { 80 } else { 132 },
                    rows: if initial { 24 } else { 40 },
                    current_row: if initial { 0 } else { 7 },
                    ..Default::default()
                })
            })),
            ..Default::default()
        };
        let mut req = dummy_request("live", source);
        req.language = language;
        let result = ScriptRunner::default()
            .with_session_hooks(hooks)
            .start(req, Arc::new(DummyTransport::new("live")), Arc::default())
            .unwrap()
            .wait()
            .await;
        assert_eq!(result.status, ScriptRunStatus::Completed, "{language:?} {:?}", result.error);
    }

    #[tokio::test]
    async fn nct_full_parity_apis_work_in_quickjs() {
        let language = ScriptLanguage::JavaScript;
        let source = r#"
                if (nct.version !== "9.8.7") throw new Error("bad version: " + nct.version);
                await nct.session.startLog("/tmp/test-script.log");
                const sliced = await nct.screen.getText(1, 2);
                if (sliced !== "row-1\nrow-2") throw new Error("bad slice: " + JSON.stringify(sliced));
                if (nct.screen.rows !== 30 || nct.screen.cols !== 120 || nct.screen.currentRow !== 4) {
                    throw new Error("bad dims: " + nct.screen.rows + "x" + nct.screen.cols + "@" + nct.screen.currentRow);
                }
                const picked = await nct.dialog.select("Pick env", ["dev", "prod"], "dev");
                if (picked !== "prod") throw new Error("bad select: " + picked);
                const mode = await nct.dialog.radio("Mode", ["fast", "safe"], "fast");
                if (mode !== "safe") throw new Error("bad radio: " + mode);
                const agreed = await nct.dialog.checkbox("Confirm?", false);
                if (agreed !== true) throw new Error("bad checkbox: " + agreed);
                const idx = await nct.screen.waitForAny(["NOPE", /READY-\d+/], 500);
                if (idx !== 1) throw new Error("bad waitForAny idx: " + idx);
                await nct.screen.clear();
                await nct.screen.sendLine("s3cr3t", { sensitive: true });
                await nct.session.stopLog();
                await nct.session.disconnect();
                "#;
        let log_events = Arc::new(Mutex::new(Vec::<String>::new()));
        let sensitive_writes = Arc::new(Mutex::new(Vec::<String>::new()));
        let disconnected = Arc::new(AtomicBool::new(false));
        let hooks = ScriptSessionHooks {
            app_version: Some("9.8.7".into()),
            get_screen_snapshot: Some(Arc::new(|_| {
                Some(ScriptScreenSnapshot {
                    lines: vec![
                        "row-0".into(),
                        "row-1".into(),
                        "row-2".into(),
                        "row-3 READY-42".into(),
                    ],
                    rows: 30,
                    cols: 120,
                    current_row: 4,
                })
            })),
            start_session_log: {
                let ev = log_events.clone();
                Some(Arc::new(move |sid, path| {
                    ev.lock().push(format!("start:{sid}:{}", path.unwrap_or_default()));
                    Ok(42)
                }))
            },
            stop_session_log: {
                let ev = log_events.clone();
                Some(Arc::new(move |sid, token| {
                    assert_eq!(token, 42);
                    ev.lock().push(format!("stop:{sid}"));
                    Ok(())
                }))
            },
            disconnect_session: {
                let d = disconnected.clone();
                Some(Arc::new(move |_| {
                    d.store(true, Ordering::SeqCst);
                    Ok(())
                }))
            },
            on_sensitive_write: {
                let sw = sensitive_writes.clone();
                Some(Arc::new(move |_sid, secret| {
                    sw.lock().push(secret.to_string());
                }))
            },
        };
        let (dlg_tx, dlg_rx) = async_channel::bounded::<ScriptDialogRequest>(8);
        let runner = ScriptRunner::default()
            .with_dialogs(dlg_tx)
            .with_session_hooks(hooks);
        let transport = Arc::new(DummyTransport::new("sess-parity"));
        let buf = Arc::new(ScriptOutputBuffer::default());
        buf.push_bytes(b"booting...\nREADY-42\n");

        let responder = tokio::spawn(async move {
            while let Ok(req) = dlg_rx.recv().await {
                let reply = match req.kind {
                    ScriptDialogKind::Form { ref fields, .. } => match fields.first().map(|f| f.field_type.as_str()) {
                        Some("select") => ScriptDialogReply::Submitted(json!({ "value": "prod" })),
                        Some("radio") => ScriptDialogReply::Submitted(json!({ "value": "safe" })),
                        Some("checkbox") => ScriptDialogReply::Submitted(json!({ "value": true })),
                        other => panic!("unexpected form field type: {other:?}"),
                    },
                    other => panic!("unexpected dialog kind: {other:?}"),
                };
                let _ = req.response.send(reply).await;
            }
        });

        let mut req = dummy_request("sess-parity", source);
        req.language = language;
        let start = std::time::Instant::now();
        let handle = runner.start(req, transport.clone(), buf.clone()).unwrap();
        let summary = handle.wait().await;
        let elapsed = start.elapsed();
        drop(handle);
        drop(runner);
        responder.await.unwrap();

        assert_eq!(summary.status, ScriptRunStatus::Completed, "lang={language:?} err={:?}", summary.error);
        assert!(elapsed >= Duration::from_millis(25), "bastion 30ms sendLine split must delay CR");
        assert_eq!(
            log_events.lock().as_slice(),
            ["start:sess-parity:/tmp/test-script.log", "stop:sess-parity"]
        );
        assert_eq!(sensitive_writes.lock().as_slice(), ["s3cr3t"]);
        assert!(disconnected.load(Ordering::SeqCst));
        assert!(buf.is_closed());
        assert_eq!(
            transport.writes.lock().as_slice(),
            ["\x1b[2J\x1b[H", "s3cr3t", "\r"]
        );
    }

    #[tokio::test]
    async fn wait_for_and_wait_for_any_timeout_recovery_retry_continue_abort() {
        // 1. Retry -> succeeds on second wait; 2. Continue -> returns "" / -1; 3. Abort -> cancels script.
        let (dlg_tx, dlg_rx) = async_channel::bounded::<ScriptDialogRequest>(8);
        let runner = ScriptRunner::default().with_dialogs(dlg_tx);
        let transport = Arc::new(DummyTransport::new("sess-recover"));
        let buf = Arc::new(ScriptOutputBuffer::default());
        let buf_for_resp = buf.clone();

        let source = r#"
            const m1 = await nct.screen.waitFor("READY", 30);
            if (m1 !== "READY") throw new Error("expected READY, got " + m1);
            const m2 = await nct.screen.waitFor("NEVER_ARRIVES", 30);
            if (m2 !== "") throw new Error("expected empty on continue, got " + m2);
            const idx = await nct.screen.waitForAny(["A", "B"], 30);
            if (idx !== -1) throw new Error("expected -1 on continue, got " + idx);
            await nct.screen.waitFor("ABORT_ME", 30);
            await nct.screen.sendLine("should-not-run");
        "#;

        let responder = tokio::spawn(async move {
            // 1st dialog: waitFor("READY") -> inject "READY" and reply "retry"
            let d1 = dlg_rx.recv().await.unwrap();
            assert!(matches!(d1.kind, ScriptDialogKind::WaitForTimeout { ref pattern, .. } if pattern == "READY"));
            buf_for_resp.push_bytes(b"READY\n");
            d1.response.send(ScriptDialogReply::Submitted(json!("retry"))).await.unwrap();

            // 2nd dialog: waitFor("NEVER_ARRIVES") -> reply "continue"
            let d2 = dlg_rx.recv().await.unwrap();
            assert!(matches!(d2.kind, ScriptDialogKind::WaitForTimeout { ref pattern, .. } if pattern == "NEVER_ARRIVES"));
            d2.response.send(ScriptDialogReply::Submitted(json!("continue"))).await.unwrap();

            // 3rd dialog: waitForAny(["A", "B"]) -> reply "continue"
            let d3 = dlg_rx.recv().await.unwrap();
            assert!(matches!(d3.kind, ScriptDialogKind::WaitForTimeout { ref pattern, .. } if pattern == "A | B"));
            d3.response.send(ScriptDialogReply::Submitted(json!("continue"))).await.unwrap();

            // 4th dialog: waitFor("ABORT_ME") -> reply "abort"
            let d4 = dlg_rx.recv().await.unwrap();
            assert!(matches!(d4.kind, ScriptDialogKind::WaitForTimeout { ref pattern, .. } if pattern == "ABORT_ME"));
            d4.response.send(ScriptDialogReply::Submitted(json!("abort"))).await.unwrap();
        });

        let handle = runner.start(dummy_request("sess-recover", source), transport.clone(), buf).unwrap();
        let summary = handle.wait().await;
        responder.await.unwrap();
        assert_eq!(summary.status, ScriptRunStatus::Cancelled);
        assert!(transport.writes.lock().is_empty(), "aborted wait must not run subsequent sendLine");
    }
    mod host_parity {
        include!("host_parity_tests.rs");
    }
    mod parity {
        include!("parity_tests.rs");
    }
}
