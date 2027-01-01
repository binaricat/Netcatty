//! Native adapter for the same exec JSONL contract as @openai/codex-sdk.
use super::*;

pub async fn probe_codex_app_server(command: &str) -> bool {
    let Ok(cwd) = std::env::current_dir() else {
        return false;
    };
    let Ok(mut child) = Process::spawn_probe(command, &["app-server", "--help"], &cwd) else {
        return false;
    };
    drop(child.0.stdin.take());
    let check = async {
        let mut stdout = child.0.stdout.take()?.take(1_048_577);
        let mut stderr = child.0.stderr.take()?.take(1_048_577);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        tokio::try_join!(stdout.read_to_end(&mut out), stderr.read_to_end(&mut err)).ok()?;
        if out.len() > 1_048_576 || err.len() > 1_048_576 || !child.0.wait().await.ok()?.success() {
            return None;
        }
        out.push(b'\n');
        out.extend(err);
        let help = String::from_utf8_lossy(&out).to_ascii_lowercase();
        Some(
            ["run the app server", "--listen", "--stdio"]
                .iter()
                .any(|s| help.contains(s)),
        )
    };
    let supported = matches!(timeout(Duration::from_secs(5), check).await, Ok(Some(true)));
    child.stop(false).await;
    supported
}

pub(super) fn model_parts(model: Option<&str>) -> (Option<&str>, Option<&str>) {
    let model = model.map(str::trim).filter(|s| !s.is_empty());
    match model.and_then(|s| s.rsplit_once('/')) {
        Some((
            name,
            effort @ ("minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"),
        )) if !name.is_empty() => (Some(name), Some(effort)),
        _ => (model, None),
    }
}

pub(super) async fn run(
    request: CodexRequest<'_>,
    cancel: &CancellationToken,
    events: Option<&Sender<AiStreamChunk>>,
    on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
) -> Result<ExternalAgentTurn, String> {
    if cancel.is_cancelled() || events.is_some_and(Sender::is_closed) {
        return Err(CANCELLED.into());
    }
    let cwd = std::path::absolute(request.cwd).map_err(|e| e.to_string())?;
    let (program, mut args) = ExternalAgentKind::CodexSdk.argv(request.command);
    let (model, effort) = model_parts(request.model);
    if let Some(model) = model {
        args.extend(["--model".into(), model.into()]);
    }
    let (sandbox, _, _) = codex_permission_wire(request.permission_mode);
    // exec cannot prompt for elevation. Keep restricted modes read-only.
    args.extend([
        "--sandbox".into(),
        sandbox.into(),
        "--cd".into(),
        cwd.to_str()
            .ok_or("invalid Codex working directory")?
            .into(),
        "--skip-git-repo-check".into(),
        "--config".into(),
        r#"approval_policy="never""#.into(),
    ]);
    if let Some(effort) = effort {
        args.extend([
            "--config".into(),
            format!("model_reasoning_effort={effort:?}"),
        ]);
    }
    let mut env = vec![];
    if let Some(server) = request.mcp_servers.as_ref().and_then(|m| m.get("netcatty")) {
        let url = server["url"].as_str().ok_or("missing MCP URL")?;
        let token = server["http_headers"]["Authorization"]
            .as_str()
            .and_then(|s| s.strip_prefix("Bearer "))
            .ok_or("missing MCP token")?;
        env.push(("NETCATTY_MCP_TOKEN".into(), token.into()));
        args.extend([
            "--config".into(),
            format!("mcp_servers.netcatty.url={}", json!(url)),
            "--config".into(),
            r#"mcp_servers.netcatty.bearer_token_env_var="NETCATTY_MCP_TOKEN""#.into(),
        ]);
        // exec cannot answer native prompts. Only the injected terminal tools
        // delegate authorization to Netcatty's scoped, per-call policy gate.
        for tool in ["get_environment", "terminal_read_context", "terminal_execute"] {
            args.extend([
                "--config".into(),
                format!(r#"mcp_servers.netcatty.tools.{tool}.approval_mode="approve""#),
            ]);
        }
    }
    if let Some(id) = request.thread_id {
        if id.is_empty() || id.starts_with('-') || id.chars().any(char::is_whitespace) {
            return Err("invalid Codex session ID".into());
        }
        args.extend(["resume".into(), id.into()]);
    }
    let mut child = Process::spawn_with_env(&program, &args, &cwd, &env)?;
    let mut input = child.0.stdin.take().ok_or("Codex stdin unavailable")?;
    let output = child.0.stdout.take().ok_or("Codex stdout unavailable")?;
    let stream = async move {
        let prompt = match request.system_context.filter(|s| !s.trim().is_empty()) {
            Some(s) => format!("{s}\n\n{}", request.prompt),
            None => request.prompt.to_owned(),
        };
        crate::ai_model_privacy::external::check_handoff().await?;
        input
            .write_all(prompt.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        drop(input);
        let mut lines = BufReader::new(output.take(32 * 1024 * 1024)).lines();
        let mut result = ExternalAgentTurn {
            text: String::new(),
            raw: vec![],
        };
        let mut seen = HashMap::new();
        let mut complete = false;
        let mut thread_started = false;
        while let Some(line) = timeout(Duration::from_secs(120), lines.next_line())
            .await
            .map_err(|_| "Codex exec timed out")?
            .map_err(|e| e.to_string())?
        {
            if line.trim().is_empty() {
                continue;
            }
            if line.len() > LINE_LIMIT {
                return Err("Codex exec event too large".to_string());
            }
            let frame: Value =
                serde_json::from_str(&line).map_err(|_| "invalid Codex exec event")?;
            let mut emit = vec![];
            match frame["type"].as_str() {
                Some("thread.started") if !thread_started => {
                    let id = frame["thread_id"].as_str().ok_or("missing thread ID")?;
                    thread_started = true;
                    if let Some(publish) = on_thread {
                        publish(id);
                    }
                }
                Some("turn.completed") => {
                    complete = true;
                    let u = &frame["usage"];
                    let input_tokens = u["input_tokens"].as_u64().unwrap_or_default();
                    let output_tokens = u["output_tokens"].as_u64().unwrap_or_default();
                    emit.push(AiStreamChunk::Usage {
                        step_input_tokens: input_tokens,
                        turn: AgentUsage {
                            input_tokens,
                            output_tokens,
                            total_tokens: Some(input_tokens.saturating_add(output_tokens)),
                            cached_input_tokens: u["cached_input_tokens"].as_u64(),
                            reasoning_tokens: u["reasoning_output_tokens"].as_u64(),
                            estimated: None,
                        },
                    });
                }
                Some("turn.failed" | "error") => {
                    let msg = frame["error"]["message"]
                        .as_str()
                        .or_else(|| frame["message"].as_str())
                        .unwrap_or("Codex exec failed");
                    if frame["type"] == "turn.failed"
                        || !(frame["willRetry"] == true
                            || frame["will_retry"] == true
                            || msg.to_ascii_lowercase().contains("retrying")
                            || msg.to_ascii_lowercase().contains("reconnecting"))
                    {
                        return Err(msg.into());
                    }
                    emit.push(AiStreamChunk::Activity(
                        super::super::activity::warning_activity(
                            format!("warn-{}", result.raw.len()),
                            msg,
                        ),
                    ));
                    emit.push(AiStreamChunk::MessageError(msg.into()));
                }
                Some("item.started" | "item.updated" | "item.completed") => {
                    item_events(&frame, &mut seen, &mut emit)
                }
                _ => {}
            }
            for event in emit {
                if let AiStreamChunk::TextDelta(text) = &event {
                    result.text.push_str(text);
                }
                if let Some(tx) = events {
                    tx.send(event).await.map_err(|_| CANCELLED)?;
                }
            }
            result.raw.push(frame);
        }
        if !complete || lines.into_inner().into_inner().limit() == 0 {
            return Err("incomplete Codex exec stream".into());
        }
        Ok(result)
    };
    let result = tokio::select! {
        biased;
        _=cancel.cancelled()=>Err(CANCELLED.to_string()),
        _=async{match events{Some(tx)=>tx.closed().await,None=>std::future::pending().await}}=>Err(CANCELLED.to_string()),
        result=stream=>result,
    };
    child.stop(false).await;
    let turn = result?;
    if !child.0.wait().await.map_err(|e| e.to_string())?.success() {
        return Err("Codex exec exited unsuccessfully".into());
    }
    Ok(turn)
}

fn item_events(frame: &Value, seen: &mut HashMap<String, String>, out: &mut Vec<AiStreamChunk>) {
    let item = &frame["item"];
    let Some(id) = item["id"].as_str() else {
        return;
    };
    let kind = item["type"].as_str().unwrap_or_default();
    if matches!(kind, "agent_message" | "reasoning") {
        let text = item["text"].as_str().unwrap_or_default();
        let prev = seen.entry(id.into()).or_default();
        if let Some(tail) = text.strip_prefix(prev.as_str()).filter(|s| !s.is_empty()) {
            out.push(if kind == "reasoning" {
                AiStreamChunk::ReasoningDelta(tail.into())
            } else {
                AiStreamChunk::TextDelta(tail.into())
            });
            *prev = text.into();
        }
        return;
    }
    if let Some(activity) = super::super::activity::codex_item_activity(
        item,
        frame["type"] == "item.completed",
    ) {
        out.push(AiStreamChunk::Activity(activity));
        return;
    }
    let (name, args) = match kind {
        "command_execution" => ("shell", json!({"command":item["command"]})),
        "mcp_tool_call" => (
            item["tool"].as_str().unwrap_or(kind),
            item["arguments"].clone(),
        ),
        _ => return,
    };
    let status = seen.entry(id.into()).or_default();
    if status.is_empty() {
        out.push(AiStreamChunk::ToolCall {
            id: id.into(),
            name: name.into(),
            arguments_json: args.to_string(),
        });
        *status = "started".into();
    }
    if frame["type"] == "item.completed" && status == "started" {
        let output = item["aggregated_output"]
            .as_str()
            .or_else(|| item["error"]["message"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if item["result"].is_null() {
                    args.to_string()
                } else {
                    item["result"].to_string()
                }
            });
        out.push(AiStreamChunk::ToolResult {
            tool_call_id: id.into(),
            output,
            is_error: item["status"] == "failed"
                || !item["error"].is_null()
                || item["exit_code"].as_i64().is_some_and(|v| v != 0),
        });
        *status = "completed".into();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt, sync::Mutex};
    fn peer(dir: &Path, script: &str) -> String {
        let path = dir.join("mock-cli");
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        path.to_str().unwrap().into()
    }
    fn request<'a>(path: &'a str, dir: &'a Path) -> CodexRequest<'a> {
        CodexRequest {
            command: path,
            cwd: dir,
            prompt: "hello",
            allow_native_questions: false,
            permission_mode: AiPermissionMode::Confirm,
            model: Some("provider/test/high"),
            thread_id: Some("previous"),
            system_context: Some("history"),
            mcp_servers: Some(build_codex_mcp_servers(
                "http://127.0.0.1:1/mcp",
                "synthetic-token",
            )),
        }
    }

    #[tokio::test]
    async fn sdk_jsonl_resume_prompt_tools_usage_and_probe() {
        let dir = tempfile::tempdir().unwrap();
        let path = peer(
            dir.path(),
            r#"
if [ "$*" = "app-server --help" ]; then echo "Run the app server" >&2; exit 0; fi
[ "$NETCATTY_MCP_TOKEN" = "synthetic-token" ]
printf '%s\n' "$@" > args
cat > prompt
cat <<'JSON'
{"type":"thread.started","thread_id":"previous"}
{"type":"item.completed","item":{"type":"reasoning","id":"r","text":"thinking"}}
{"type":"item.started","item":{"type":"mcp_tool_call","id":"t","tool":"list","arguments":{}}}
{"type":"item.completed","item":{"type":"mcp_tool_call","id":"t","tool":"list","result":{"ok":true}}}
{"type":"item.updated","item":{"type":"agent_message","id":"a","text":"par"}}
{"type":"item.completed","item":{"type":"agent_message","id":"a","text":"partial"}}
{"type":"turn.completed","usage":{"input_tokens":5,"cached_input_tokens":2,"output_tokens":3}}
JSON"#,
        );
        assert!(probe_codex_app_server(&path).await);
        let (tx, rx) = async_channel::bounded(10);
        let id = Mutex::new(String::new());
        let on_thread = |v: &str| *id.lock().unwrap() = v.into();
        let result = run_managed_codex_turn(
            ExternalAgentKind::CodexSdk,
            request(&path, dir.path()),
            &CancellationToken::new(),
            Some(&tx),
            Some(&on_thread),
        )
        .await
        .unwrap();
        assert_eq!(id.into_inner().unwrap(), "previous");
        assert_eq!(result.text, "partial");
        let args = fs::read_to_string(dir.path().join("args")).unwrap();
        assert!(args.starts_with(
            "exec\n--experimental-json\n--model\nprovider/test\n--sandbox\nread-only\n"
        ));
        assert!(args.contains("model_reasoning_effort=\"high\""));
        assert!(args.contains("mcp_servers.netcatty.tools.get_environment.approval_mode=\"approve\""));
        assert!(!args.contains("default_tools_approval_mode"));
        assert!(!args.contains("synthetic-token"));
        assert!(args.ends_with("resume\nprevious\n"));
        assert_eq!(
            fs::read_to_string(dir.path().join("prompt")).unwrap(),
            "history\n\nhello"
        );
        assert!(matches!(
            rx.try_recv(),
            Ok(AiStreamChunk::ReasoningDelta(_))
        ));
        assert!(matches!(rx.try_recv(), Ok(AiStreamChunk::ToolCall { .. })));
        assert!(matches!(
            rx.try_recv(),
            Ok(AiStreamChunk::ToolResult {
                is_error: false,
                ..
            })
        ));
        assert!(matches!(rx.try_recv(), Ok(AiStreamChunk::TextDelta(_))));
        assert!(matches!(rx.try_recv(), Ok(AiStreamChunk::TextDelta(_))));
        assert!(
            matches!(rx.try_recv(),Ok(AiStreamChunk::Usage{step_input_tokens:5,turn}) if turn.total_tokens==Some(8))
        );
        assert!(rx.is_empty());
    }
    #[tokio::test]
    async fn sdk_rejects_partial_turn_failure_and_invalid_resume() {
        let dir = tempfile::tempdir().unwrap();
        for script in [
            r#"echo '{"type":"turn.failed","error":{"message":"oops"}}'"#,
            r#"echo '{"type":"turn.started"}'"#,
            r#"echo '{"type":"turn.completed"}';exit 1"#,
        ] {
            let path = peer(dir.path(), script);
            assert!(!probe_codex_app_server(&path).await);
            assert!(run(
                request(&path, dir.path()),
                &CancellationToken::new(),
                None,
                None
            )
            .await
            .is_err());
        }
        let path = peer(dir.path(), "touch started");
        let mut unsafe_id = request(&path, dir.path());
        unsafe_id.thread_id = Some("--last");
        assert!(run(unsafe_id, &CancellationToken::new(), None, None)
            .await
            .is_err());
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert_eq!(
            run(request(&path, dir.path()), &cancel, None, None)
                .await
                .unwrap_err(),
            CANCELLED
        );
        assert!(!dir.path().join("started").exists());
    }

    #[test]
    fn sdk_emits_structured_agent_activities_for_file_change_web_search_and_plan() {
        use netcatty_domain::agent_activity::{ActivityDetail, ActivityStatus, FileChangeKind};
        let mut seen = HashMap::new();
        let mut out = Vec::new();
        item_events(
            &json!({"type":"item.started","item":{"id":"fc1","type":"file_change","changes":[{"path":"src/main.rs","kind":"update"}]}}),
            &mut seen,
            &mut out,
        );
        item_events(
            &json!({"type":"item.completed","item":{"id":"fc1","type":"file_change","status":"completed","changes":[{"path":"src/main.rs","kind":"update"}]}}),
            &mut seen,
            &mut out,
        );
        item_events(
            &json!({"type":"item.completed","item":{"id":"ws1","type":"web_search","query":"rust gpui"}}),
            &mut seen,
            &mut out,
        );
        item_events(
            &json!({"type":"item.completed","item":{"id":"pl1","type":"todo_list","items":[{"text":"step 1","completed":true}]}}),
            &mut seen,
            &mut out,
        );
        assert_eq!(out.len(), 4);
        assert!(matches!(
            &out[0],
            AiStreamChunk::Activity(a) if a.id == "fc1" && matches!(&a.detail, ActivityDetail::FileChange { status: ActivityStatus::Running, changes } if changes.len() == 1 && matches!(changes[0].kind, FileChangeKind::Update))
        ));
        assert!(matches!(
            &out[1],
            AiStreamChunk::Activity(a) if a.id == "fc1" && matches!(&a.detail, ActivityDetail::FileChange { status: ActivityStatus::Completed, .. })
        ));
        assert!(matches!(
            &out[2],
            AiStreamChunk::Activity(a) if a.id == "ws1" && matches!(&a.detail, ActivityDetail::WebSearch { query, .. } if query == "rust gpui")
        ));
        assert!(matches!(
            &out[3],
            AiStreamChunk::Activity(a) if a.id == "pl1" && matches!(&a.detail, ActivityDetail::PlanUpdate { items, .. } if items.len() == 1 && items[0].completed)
        ));
    }
}
