use super::*;
use tokio::io::{duplex, split, AsyncBufRead};

async fn receive(reader: &mut (impl AsyncBufRead + Unpin)) -> Value {
    let mut line = String::new();
    assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
    serde_json::from_str(&line).unwrap()
}

async fn send(writer: &mut (impl AsyncWrite + Unpin), frame: Value) {
    writer
        .write_all(format!("{frame}\n").as_bytes())
        .await
        .unwrap();
}

fn delta(value: &str) -> Value {
    json!({"type": "stream_event", "session_id": "claude-test", "event": {
        "type": "content_block_delta", "delta": {"type": "text_delta", "text": value}
    }})
}

fn result(id: &str) -> Value {
    json!({"type": "result", "session_id": "claude-test", "subtype": "success", "is_error": false,
        "user_message_uuids": [id], "num_turns": 1})
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scenario {
    SameReply,
    ResultConfirmation,
    NextReply,
    NextReplyResultConfirmation,
    NextEmpty,
    FailedEmpty,
    FailedAfterApproval,
    Cancel,
    DropDelivery,
}

async fn drive(scenario: Scenario) {
    let (client_pipe, peer_pipe) = duplex(16_384);
    let (output, input) = split(client_pipe);
    let (peer_read, mut peer_write) = split(peer_pipe);
    let mut peer_read = BufReader::new(peer_read);
    let (events, stream) = async_channel::unbounded();
    let cancel = CancellationToken::new();
    let mut client = Client {
        input,
        output: BufReader::new(output),
        partial: Vec::new(),
        remaining: 64 * 1024,
        permission_mode: AiPermissionMode::Confirm,
        events: Some(&events),
        cancel: &cancel,
        emitted_tool_calls: HashSet::new(),
    };
    let first = ClaudeRequest {
        command: "synthetic",
        cwd: Path::new("."),
        prompt: "first prompt",
        permission_mode: AiPermissionMode::Confirm,
        model: None,
        resume_session_id: None,
        mcp_config_json: None,
        system_context: None,
        tool_integration_mode: None,
    };
    let peer = async {
        let init = receive(&mut peer_read).await;
        send(
            &mut peer_write,
            json!({"type": "control_response", "response": {
                "subtype": "success", "request_id": init["request_id"]
            }}),
        )
        .await;
        let first_message = receive(&mut peer_read).await;
        let first_id = first_message["uuid"].as_str().unwrap();
        if scenario == Scenario::NextReply {
            for state in ["queued", "started"] {
                send(&mut peer_write, json!({
                    "type": "command_lifecycle", "command_uuid": first_id,
                    "state": state, "session_id": "claude-test"
                })).await;
            }
        }
        send(
            &mut peer_write,
            json!({"type": "system", "session_id": "claude-test", "subtype": "init"}),
        )
        .await;
        let mut initial_reply = delta("first answer. ");
        initial_reply["user_message_uuid"] = json!(first_id);
        send(&mut peer_write, initial_reply).await;
        let AiStreamChunk::NativeSteerReady(steering) = stream.recv().await.unwrap() else {
            panic!("missing Claude steering channel");
        };
        assert!(matches!(
            stream.recv().await.unwrap(),
            AiStreamChunk::TextDelta(_)
        ));

        // Leave a partial frame in stdout when steering becomes ready for stdin.
        peer_write.write_all(b"{\"type\":").await.unwrap();
        tokio::task::yield_now().await;
        let (accepted, confirmation) = async_channel::bounded(1);
        steering
            .send(ExternalSteerRequest {
                text: "new instruction".into(),
                accepted,
            })
            .await
            .unwrap();
        let sent = receive(&mut peer_read).await;
        assert_eq!(sent["session_id"], "claude-test");
        assert_eq!(sent["priority"], "next");
        assert_eq!(sent["origin"]["kind"], "human");
        assert_eq!(sent["message"]["content"][0]["text"], "new instruction");
        let id = sent["uuid"].as_str().unwrap();
        let replay = format!(
            "\"user\",\"session_id\":\"claude-test\",\"uuid\":\"{id}\",\"isReplay\":true}}\n"
        );
        peer_write.write_all(replay.as_bytes()).await.unwrap();
        send(&mut peer_write, delta("still first. ")).await;
        assert!(matches!(
            stream.recv().await.unwrap(),
            AiStreamChunk::TextDelta(_)
        ));
        assert_eq!(
            confirmation.try_recv(),
            Err(async_channel::TryRecvError::Empty)
        );
        if scenario == Scenario::Cancel {
            cancel.cancel();
            assert!(confirmation.recv().await.is_err());
            return;
        }

        let starts_reply = matches!(
            scenario,
            Scenario::NextReply | Scenario::NextReplyResultConfirmation | Scenario::NextEmpty
                | Scenario::FailedEmpty | Scenario::FailedAfterApproval
        );
        if starts_reply {
            send(&mut peer_write, result(first_id)).await;
        }
        if scenario == Scenario::NextEmpty {
            send(&mut peer_write, result(id)).await;
            assert!(!confirmation.recv().await.unwrap());
            return;
        }
        if scenario == Scenario::FailedAfterApproval {
            send(&mut peer_write, json!({"type":"stream_event", "session_id":"claude-test",
                "event":{"type":"content_block_start", "content_block":{
                    "type":"tool_use", "name":"Read", "id":"read-1", "input":{}}}})).await;
            send(&mut peer_write, json!({"type":"control_request", "request_id":"approve",
                "request":{"subtype":"can_use_tool", "tool_use_id":"read-1", "tool_name":"Read"}})).await;
            assert!(matches!(stream.recv().await.unwrap(), AiStreamChunk::NativeReplyStarted));
            let AiStreamChunk::ToolApprovalRequired { tool_call_id, respond, .. } = stream.recv().await.unwrap() else {
                panic!("expected one live approval");
            };
            assert_eq!(tool_call_id, "read-1");
            assert_eq!(confirmation.try_recv(), Err(async_channel::TryRecvError::Empty));
            respond.send(true).await.unwrap();
            let decision = receive(&mut peer_read).await;
            assert_eq!(decision["response"]["response"]["behavior"], "allow");
            send(&mut peer_write, json!({"type":"user", "session_id":"claude-test",
                "message":{"content":[{"type":"tool_result", "tool_use_id":"read-1", "content":"read ok"}]}})).await;
        }
        if matches!(scenario, Scenario::FailedEmpty | Scenario::FailedAfterApproval) {
            let mut failure = result(id);
            failure["subtype"] = json!("error_during_execution");
            failure["is_error"] = json!(true);
            send(&mut peer_write, failure).await;
            if scenario == Scenario::FailedEmpty {
                assert!(!confirmation.recv().await.unwrap());
                return;
            }
            let AiStreamChunk::NativeSteerAccepted { delivery, .. } = stream.recv().await.unwrap() else {
                panic!("expected attributed execution without a second approval");
            };
            delivery.send(true).await.unwrap();
            assert!(confirmation.recv().await.unwrap());
            assert!(matches!(stream.recv().await.unwrap(), AiStreamChunk::ToolCall { id, .. } if id == "read-1"));
            assert!(matches!(stream.recv().await.unwrap(), AiStreamChunk::ToolResult { tool_call_id, output, .. }
                if tool_call_id == "read-1" && output == "read ok"));
            return;
        }
        if scenario != Scenario::ResultConfirmation {
            let mut reply = delta("new answer.");
            if scenario != Scenario::NextReplyResultConfirmation {
                reply["user_message_uuids"] = json!([first_id, id]);
            }
            send(&mut peer_write, reply).await;
        }
        send(&mut peer_write, result(id)).await;
        if starts_reply {
            assert!(matches!(stream.recv().await.unwrap(), AiStreamChunk::NativeReplyStarted));
        }
        let AiStreamChunk::NativeSteerAccepted {
            text,
            delivery,
        } = stream.recv().await.unwrap()
        else {
            panic!("accepted instruction must precede its reply");
        };
        assert_eq!(text, "new instruction");
        assert_eq!(
            confirmation.try_recv(),
            Err(async_channel::TryRecvError::Empty)
        );
        if scenario == Scenario::DropDelivery {
            drop(delivery);
            assert!(confirmation.recv().await.is_err());
        } else {
            delivery.try_send(true).unwrap();
            assert!(confirmation.recv().await.unwrap());
        }
        if scenario != Scenario::ResultConfirmation {
            assert!(
                matches!(stream.recv().await.unwrap(), AiStreamChunk::TextDelta(text) if text == "new answer.")
            );
        }
    };
    let (turn, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(client.run(&first, None, true), peer)
    })
    .await
    .unwrap();
    if scenario == Scenario::Cancel {
        assert_eq!(turn.err().as_deref(), Some(CANCELLED));
        assert!(stream.try_recv().is_err());
    } else if matches!(scenario, Scenario::FailedEmpty | Scenario::FailedAfterApproval) {
        assert_eq!(turn.err().as_deref(), Some("Claude turn failed"));
        assert!(stream.try_recv().is_err());
    } else {
        let expected = if matches!(scenario, Scenario::ResultConfirmation | Scenario::NextEmpty) {
            "first answer. still first. "
        } else {
            "first answer. still first. new answer."
        };
        assert_eq!(turn.unwrap().text, expected);
    }
}

#[tokio::test]
async fn native_input_is_confirmed_by_reply_or_result_uuid() {
    drive(Scenario::SameReply).await;
    drive(Scenario::ResultConfirmation).await;
}

#[tokio::test]
async fn native_input_survives_an_earlier_result_on_the_same_stream() {
    drive(Scenario::NextReply).await;
    drive(Scenario::NextReplyResultConfirmation).await;
    drive(Scenario::NextEmpty).await;
}

#[tokio::test]
async fn failed_follow_up_preserves_executed_work_and_rejects_empty_input() {
    drive(Scenario::FailedEmpty).await;
    drive(Scenario::FailedAfterApproval).await;
}

#[tokio::test]
async fn cancellation_drops_unconfirmed_text_for_the_ui_to_keep() {
    drive(Scenario::Cancel).await;
    drive(Scenario::DropDelivery).await;
}
