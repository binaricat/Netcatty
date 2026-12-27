use super::*;
use crate::ai::{AiProviderKind as Provider, CattyAiService};
use crate::types::AiTurnRequest;
use std::{sync::Arc, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

const TOOL: &str = "remote_desktop_read_screen";

async fn receive(listener: &TcpListener, events: Vec<Value>) -> Value {
    let (socket, _) = listener.accept().await.unwrap();
    let mut reader = BufReader::new(socket);
    let mut length = 0;
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).await.unwrap() > 0);
        if line == "\r\n" {
            break;
        }
        if let Some(size) = line.to_lowercase().strip_prefix("content-length:") {
            length = size.trim().parse().unwrap();
        }
    }
    let mut data = vec![0; length];
    reader.read_exact(&mut data).await.unwrap();
    let body = events
        .iter()
        .map(|event| format!("data: {event}\n\n"))
        .collect::<String>();
    reader.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
    serde_json::from_slice(&data).unwrap()
}

fn events(provider: Provider, step: usize) -> Vec<Value> {
    let args = json!({"sessionId":"desk-A"});
    let id = format!("call-{step}");
    let done = step == 2;
    match provider {
        Provider::Anthropic if done => {
            vec![json!({"type":"content_block_delta","delta":{"type":"text_delta","text":"done"}})]
        }
        Provider::Anthropic => vec![
            json!({"type":"content_block_start","index":0,"content_block":{"type":"tool_use","id":id,"name":TOOL,"input":{}}}),
            json!({"type":"content_block_delta","index":0,"delta":{"type":"input_json_delta","partial_json":args.to_string()}}),
        ],
        Provider::GoogleGemini => {
            let part = if done {
                json!({"text":"done"})
            } else {
                json!({"functionCall":{"id":id,"name":TOOL,"args":args}})
            };
            vec![json!({"candidates":[{"content":{"role":"model","parts":[part]}}]})]
        }
        Provider::OpenAi => {
            let output = if done {
                json!([])
            } else {
                json!([{"type":"function_call","call_id":id,"name":TOOL,"arguments":args.to_string()}])
            };
            vec![json!({"type":"response.completed","response":{"output":output}})]
        }
        Provider::OpenAiCompatible => {
            let delta = if done {
                json!({"content":"done"})
            } else {
                json!({"tool_calls":[{"index":0,"id":id,"type":"function","function":{"name":TOOL,"arguments":args.to_string()}}]})
            };
            vec![
                json!({"choices":[{"index":0,"delta":delta,"finish_reason":if done {"stop"}else{"tool_calls"}}]}),
            ]
        }
    }
}

async fn exercise(provider: Provider, cancel_at_prompt: bool, mode: &str, tool: &str) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut req:AiTurnRequest=serde_json::from_value(json!({"provider":provider,"model":"gpt-4o","baseUrl":format!("http://{}",listener.local_addr().unwrap()),"apiKey":"","permissionMode":mode,"maxSteps":3,"messages":[{"role":"user","content":"fixture"}],"tools":[{"name":tool,"isWriteTool":tool=="remote_desktop_act","description":"fixture","parametersSchema":{"type":"object"}}]})).unwrap();
    if provider == Provider::OpenAi {
        req.responses_config = Some(crate::types::AiResponsesConfig {
            source: Value::Null,
            explicit_reasoning_effort: false,
        });
    }
    let mut bytes = std::io::Cursor::new(Vec::new());
    let format = if matches!(provider, Provider::OpenAi | Provider::GoogleGemini) {
        image::ImageFormat::Jpeg
    } else {
        image::ImageFormat::Png
    };
    let media = format.to_mime_type();
    image::RgbImage::from_pixel(3, 2, image::Rgb([47, 85, 113]))
        .write_to(&mut bytes, format)
        .unwrap();
    let expected = bytes.into_inner();
    let sent = expected.clone();
    let live = Arc::new(());
    let owner = Arc::downgrade(&live);
    let exec: ToolExecutorFn = Arc::new(move |_, _| {
        let live = live.clone();
        let bytes = sent.clone();
        Box::pin(async move {
            let frame = DesktopFrame {
                session: "desk-A".into(),
                capture: "capture-A".into(),
                media: media.into(),
                bytes,
                current: Box::new(move || Arc::strong_count(&live) > 0),
            };
            assert!(desktop_frame_sender().unwrap().try_send(frame).is_ok());
            Ok(
                json!({"ok":true,"sessionId":"desk-A","captureId":"capture-A","mediaType":media})
                    .to_string(),
            )
        })
    });
    let cancel = CancellationToken::new();
    let rx = CattyAiService::new()
        .unwrap()
        .stream_turn_with_executor(req, cancel.clone(), Some(exec))
        .await
        .unwrap();
    let mut first = events(provider, 0);
    if tool != TOOL {
        assert_eq!(provider, Provider::OpenAiCompatible);
        let function = &mut first[0]["choices"][0]["delta"]["tool_calls"][0]["function"];
        function["name"] = json!(tool);
        function["arguments"] = json!(
            json!({"sessionId":"desk-A","actions":[{"type":"click","x":12,"y":34}]}).to_string()
        );
    }
    let initial = receive(&listener, first).await;
    let encoded = STANDARD.encode(&expected);
    assert!(!initial.to_string().contains(&encoded));
    if mode == "auto" {
        let body = receive(&listener, events(provider, 2)).await;
        assert_eq!(body.to_string().matches(&encoded).count(), 1);
    }
    let mut approvals = 0;
    let mut done = false;
    while let Ok(chunk) = rx.recv().await {
        match chunk {
            AiStreamChunk::ToolApprovalRequired {
                arguments_json,
                respond,
                tool_name,
                ..
            } => {
                assert!(
                    crate::ai::permission_grants::build_grants_from_approval(
                        &tool_name,
                        &json!({}),
                        None
                    )
                    .is_empty()
                );
                assert!(arguments_json.contains("desk-A") && !arguments_json.contains(&encoded));
                assert_ne!(mode, "auto");
                approvals += 1;
                if cancel_at_prompt {
                    cancel.cancel();
                    continue;
                }
                respond.send(approvals == 1).await.unwrap();
                let body = receive(&listener, events(provider, approvals)).await;
                if approvals == 2 {
                    assert!(!body.to_string().contains(&encoded));
                    continue;
                }
                let path = match provider {
                    Provider::OpenAiCompatible => "/messages/3/content/1/image_url/url",
                    Provider::OpenAi => "/input/2/output/1/image_url",
                    Provider::GoogleGemini => {
                        "/contents/2/parts/0/functionResponse/parts/0/inlineData/data"
                    }
                    Provider::Anthropic => "/messages/2/content/0/content/1/source/data",
                };
                let data = body
                    .pointer(path)
                    .and_then(Value::as_str)
                    .expect("missing screenshot part");
                assert!(STANDARD.decode(data.rsplit(',').next().unwrap()).unwrap() == expected);
                assert!(body.to_string().matches(&encoded).count() == 1);
            }
            AiStreamChunk::ToolResult { output, .. } => assert!(!output.contains(&encoded)),
            AiStreamChunk::Done => done = true,
            AiStreamChunk::Error(_) => panic!("unexpected provider error"),
            _ => {}
        }
    }
    assert_eq!(done, !cancel_at_prompt);
    assert_eq!(
        approvals,
        if mode == "auto" {
            0
        } else if cancel_at_prompt {
            1
        } else {
            2
        }
    );
    assert!(owner.upgrade().is_none());
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn next_request_only_and_no_bytes_in_tool_history() {
    for provider in [
        Provider::OpenAiCompatible,
        Provider::Anthropic,
        Provider::GoogleGemini,
        Provider::OpenAi,
    ] {
        tokio::time::timeout(
            Duration::from_secs(6),
            exercise(provider, false, "confirm", TOOL),
        )
        .await
        .expect("loopback timeout");
    }
}

#[tokio::test]
async fn cancel_releases_pending_frame_without_posting() {
    tokio::time::timeout(
        Duration::from_secs(6),
        exercise(Provider::OpenAiCompatible, true, "confirm", TOOL),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn only_matching_live_capture_can_leave_the_executor() {
    for (session, capture, active) in [
        ("other", "a", true),
        ("desk", "old", true),
        ("desk", "a", false),
    ] {
        let exec: ToolExecutorFn = Arc::new(move |_, _| {
            Box::pin(async move {
                let frame = DesktopFrame {
                    session: session.into(),
                    capture: capture.into(),
                    media: "image/png".into(),
                    bytes: vec![],
                    current: Box::new(move || active),
                };
                assert!(desktop_frame_sender().unwrap().try_send(frame).is_ok());
                Ok(
                    json!({"ok":true,"sessionId":session,"captureId":"a","mediaType":"image/png"})
                        .to_string(),
                )
            })
        });
        let (_, frame) = execute(&exec, TOOL, json!({"sessionId":"desk"})).await;
        assert!(frame.is_none());
        assert!(desktop_frame_sender().is_none());
    }
}

#[tokio::test]
async fn auto_shares_live_reads_and_action_results_without_prompting() {
    for tool in [TOOL, "remote_desktop_act"] {
        tokio::time::timeout(
            Duration::from_secs(6),
            exercise(Provider::OpenAiCompatible, false, "auto", tool),
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn observer_still_asks_before_sharing_pixels() {
    tokio::time::timeout(
        Duration::from_secs(6),
        exercise(Provider::OpenAiCompatible, false, "observer", TOOL),
    )
    .await
    .unwrap();
}
