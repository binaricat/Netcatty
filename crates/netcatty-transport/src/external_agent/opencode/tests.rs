use super::*;
use crate::ElicitationAction;
use std::{fs, os::unix::fs::PermissionsExt};

fn request<'a>(cwd: &'a Path, command: &'a str) -> OpenCodeRequest<'a> {
    OpenCodeRequest {
        command,
        cwd,
        prompt: "local",
        system_context: Some("fixture"),
        model: Some("provider/org/model"),
        resume_session_id: None,
        mcp: None,
        tool_integration_mode: "disabled",
        permission_mode: AiPermissionMode::Observer,
    }
}
async fn run(mode: &str) -> (Result<ExternalAgentTurn, String>, String, Vec<String>) {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path();
    let peer = cwd.join("peer");
    fs::write(&peer, include_str!("peer.py")).unwrap();
    fs::set_permissions(&peer, fs::Permissions::from_mode(0o700)).unwrap();
    fs::write(cwd.join("mode"), mode).unwrap();
    fs::write(cwd.join("directory"), cwd.to_str().unwrap()).unwrap();
    let mut req = request(cwd, peer.to_str().unwrap());
    if mode == "resume" {
        req.resume_session_id = Some("ses_previous");
    }
    if mode == "permission" {
        req.permission_mode = AiPermissionMode::Confirm;
        req.tool_integration_mode = "skills";
    }
    let (tx, rx) = async_channel::unbounded();
    let cancel = CancellationToken::new();
    let thread = std::sync::Mutex::new(String::new());
    let mut log = Vec::new();
    let turn = async {
        let out = run_opencode_turn(
            req,
            &cancel,
            Some(&tx),
            Some(&|id| *thread.lock().unwrap() = id.into()),
        )
        .await;
        tx.close();
        out
    };
    let ui = async {
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::CodebuddyElicitationRequired {
                    fields,
                    source,
                    respond,
                    ..
                } => {
                    assert_eq!(source.as_deref(), Some("opencode-native"));
                    log.push("question".into());
                    if mode == "cancel" {
                        cancel.cancel();
                        continue;
                    }
                    if fields.len() == 1 || mode == "decline" {
                        respond
                            .send((ElicitationAction::Decline, None))
                            .await
                            .unwrap();
                    } else {
                        assert_eq!(fields[0].options[0].label, "Alpha - one");
                        let answers = json!({"q0":["Beta","Alpha"],"q1":" note "});
                        respond
                            .send((
                                ElicitationAction::Accept,
                                Some(answers.as_object().unwrap().clone()),
                            ))
                            .await
                            .unwrap();
                    }
                }
                AiStreamChunk::CodebuddyElicitationCompleted(_) => log.push("closed".into()),
                AiStreamChunk::ToolApprovalRequired { respond, .. } => {
                    assert_eq!(mode, "permission");
                    respond.send(true).await.unwrap();
                }
                AiStreamChunk::TextDelta(text) => log.push(text),
                AiStreamChunk::ReasoningDelta(text) => log.push(text),
                AiStreamChunk::Usage { turn, .. } => {
                    assert_eq!(turn.input_tokens, 16);
                    assert_eq!(turn.cached_input_tokens, Some(6));
                    assert_eq!(turn.total(), 20);
                    log.push("usage".into());
                }
                _ => panic!("unexpected stream chunk"),
            }
        }
    };
    let (result, ()) = timeout(Duration::from_secs(8), async { tokio::join!(turn, ui) })
        .await
        .unwrap();
    let pid = fs::read_to_string(cwd.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(unsafe { libc::kill(pid, 0) }, -1);
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ESRCH)
    );
    assert!(!cwd.join("wrong").exists());
    if result.is_ok() {
        assert_eq!(
            thread.into_inner().unwrap(),
            if mode == "resume" {
                "ses_previous"
            } else {
                "ses_fixture"
            }
        );
    }
    let trace = fs::read_to_string(cwd.join("trace")).unwrap_or_default();
    (result, trace, log)
}

#[tokio::test]
async fn opencode_scoped_stream_queues_and_rejects_questions() {
    let (result, _, usage) = run("usage").await;
    result.unwrap();
    assert_eq!(usage.iter().filter(|v| v.as_str() == "usage").count(), 1);
    let (result, trace, events) = run("questions").await;
    assert_eq!(result.unwrap().text, "猫ok");
    assert_eq!(trace.matches("/question/").count(), 2);
    assert!(trace.contains("/question/q2/reject"));
    assert_eq!(events.iter().filter(|v| v.as_str() == "closed").count(), 2);
    assert_eq!(
        events.iter().filter(|v| v.as_str() == "question").count(),
        2
    );
    for mode in ["invalid", "decline", "permission", "resume"] {
        let (result, trace, events) = run(mode).await;
        assert_eq!(result.unwrap().text, "猫ok");
        assert!(events.contains(&"plan".to_owned()));
        if mode == "resume" {
            assert!(!trace.contains("\"/session\""));
        }
        if matches!(mode, "invalid" | "decline") {
            assert!(trace.contains("/reject"));
        }
        if mode == "permission" {
            assert!(trace.contains("/permission/perm/reply"));
        }
    }
}
#[tokio::test]
async fn opencode_denies_untrusted_listener_and_cleans_up_cancelled_questions() {
    for mode in ["noauth", "redirect", "wronghost", "wrongport"] {
        let (result, trace, _) = run(mode).await;
        assert!(result.is_err());
        assert!(trace.is_empty());
    }
    for mode in ["cancel", "reply-failed", "error"] {
        let (result, trace, events) = run(mode).await;
        assert!(result.is_err());
        assert!(trace.contains("/session/ses_fixture/abort"));
        if mode == "cancel" {
            assert_eq!(result.as_ref().err().unwrap().as_str(), CANCELLED);
            assert!(events.contains(&"closed".into()));
            assert!(!trace.contains("/question/"));
        }
        if mode == "error" {
            assert_eq!(
                result.as_ref().err().unwrap().as_str(),
                "OpenCode session failed"
            );
        }
    }
}
#[test]
fn opencode_permissions_and_mcp_are_constrained() {
    let mut req = request(Path::new("/tmp"), "/tmp/fake");
    req.tool_integration_mode = "skills";
    assert_eq!(config(&req).unwrap()["permission"]["bash"], "deny");
    req.tool_integration_mode = "mcp";
    req.mcp = Some(("http://127.0.0.1:1234/mcp", "fixture"));
    assert_eq!(
        config(&req).unwrap()["mcp"]["netcatty"]["headers"]["Authorization"],
        "Bearer fixture"
    );
    for invalid in [
        "http://localhost:1234/mcp",
        "https://example.invalid:1234/mcp",
        "http://127.0.0.1:1234/mcp?evil",
    ] {
        req.mcp = Some((invalid, "fixture"));
        assert!(config(&req).is_err());
    }
}
