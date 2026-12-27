use super::*;
use crate::ElicitationAction;

async fn run(mode: &str, kind: ExternalAgentKind, enabled: bool, expected_count: usize) {
    let dir = fixture(mode);
    fs::write(
        dir.path().join("question_peer.py"),
        include_str!("question_peer.py"),
    )
    .unwrap();
    let prompt = format!("question {mode}");
    let mut req = request(dir.path(), &prompt);
    req.allow_native_questions = enabled;
    req.permission_mode = if mode == "qa-grok" {
        AiPermissionMode::Observer
    } else {
        AiPermissionMode::Auto
    };
    let (tx, rx) = async_channel::bounded(16);
    let cancel = CancellationToken::new();
    let run = async {
        let result = run_managed_acp_turn(kind, req, &cancel, Some(&tx), None, None).await;
        drop(tx);
        result
    };
    let watch = async {
        let mut seen = 0;
        let mut withdrawn = None;
        let mut tool_answers = 0;
        let mut forms = 0;
        while let Ok(chunk) = rx.recv().await {
            match chunk {
                AiStreamChunk::CodebuddyElicitationRequired {
                    elicitation_id,
                    source,
                    fields,
                    respond,
                    ..
                } => {
                    seen += 1;
                    let choice = if source.as_deref() == Some("grok") {
                        assert_eq!(mode, "qa-grok");
                        assert_eq!(fields[0].options[0].label, "qa - sandbox");
                        if seen == 1 {
                            (
                                ElicitationAction::Accept,
                                json!({"q0":"qa","q1":["B","A"],"q2":" short explanation "}),
                            )
                        } else {
                            (ElicitationAction::Cancel, Value::Null)
                        }
                    } else if source.as_deref() == Some("codebuddy-native") {
                        assert_eq!(mode, "qa-native");
                        assert_eq!(fields[0].options[0].label, "qa - sandbox");
                        assert_eq!(fields[1].field_type, "array");
                        tool_answers += 1;
                        if tool_answers == 1 {
                            (
                                ElicitationAction::Accept,
                                json!({"q_0":"qa","q_1":["B","A"],"q_2":"short explanation"}),
                            )
                        } else {
                            (ElicitationAction::Cancel, Value::Null)
                        }
                    } else {
                        assert_eq!(fields.len(), 3);
                        forms += 1;
                        match forms {
                            1 => (
                                ElicitationAction::Accept,
                                json!({"count":if mode=="qa-invalid"{9}else{2},"ok":false,"env":["dev"]}),
                            ),
                            2 => (ElicitationAction::Decline, Value::Null),
                            _ => {
                                withdrawn = Some((elicitation_id, respond));
                                continue;
                            }
                        }
                    };
                    respond
                        .try_send((choice.0, choice.1.as_object().cloned()))
                        .unwrap();
                }
                AiStreamChunk::CodebuddyElicitationCompleted(id) => {
                    assert_eq!(withdrawn.take().unwrap().0, id);
                }
                AiStreamChunk::ToolApprovalRequired {
                    tool_name,
                    arguments_json,
                    respond,
                    ..
                } if mode == "qa-plan" => {
                    assert_eq!(tool_name, "Grok plan review");
                    let args: Value = serde_json::from_str(&arguments_json).unwrap();
                    assert_eq!(args["interactionKind"], "plan-review");
                    respond.try_send(args["plan"] == "inspect").unwrap();
                }
                AiStreamChunk::ToolApprovalRequired { .. } => {
                    panic!("question must not become an approval")
                }
                _ => {}
            }
        }
        assert!(withdrawn.is_none());
        seen
    };
    let (turn, seen) = timeout(Duration::from_secs(8), async { tokio::join!(run, watch) })
        .await
        .unwrap();
    let turn = turn.unwrap();
    assert_eq!(seen, expected_count);
    assert!(!json!(turn.raw).to_string().contains("short explanation"));
    assert_eq!(turn.text.contains("live"), seen >= 3);
    let messages = trace(dir.path());
    let caps = &messages[0]["params"]["clientCapabilities"];
    assert_eq!(
        caps["_meta"]["codebuddy.ai"]["question"] == true,
        mode == "qa-native"
    );
    assert_eq!(
        caps["elicitation"]["form"].is_object(),
        seen != 0 && mode != "qa-grok"
    );
    assert_reaped(dir.path());
}

#[tokio::test]
async fn codebuddy_native_asks_even_in_auto_mode_and_returns_original_labels() {
    run("qa-native", ExternalAgentKind::CodeBuddy, true, 5).await;
}

#[tokio::test]
async fn codebuddy_form_lifecycle_does_not_depend_on_native_tool_switch() {
    run("qa-forms", ExternalAgentKind::CodeBuddy, false, 3).await;
    run("qa-invalid", ExternalAgentKind::CodeBuddy, false, 1).await;
}

#[tokio::test]
async fn opencode_form_capability_is_opt_in_and_generic_acp_does_not_opt_in() {
    run("qa-open", ExternalAgentKind::OpenCode, true, 3).await;
    run("qa-off", ExternalAgentKind::OpenCode, false, 0).await;
    run("qa-generic", ExternalAgentKind::Acp, true, 0).await;
}

#[tokio::test]
async fn grok_observer_answers_questions_without_granting_tools() {
    run("qa-grok", ExternalAgentKind::Grok, false, 2).await;
}

#[tokio::test]
async fn grok_plan_requires_approval_even_in_auto_mode() {
    run("qa-plan", ExternalAgentKind::Grok, false, 0).await;
}
