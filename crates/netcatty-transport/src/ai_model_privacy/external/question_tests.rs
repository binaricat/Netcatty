use super::*;
use crate::external_agent::{
    run_managed_acp_turn, run_managed_codex_turn, AcpRequest, CodexRequest, ExternalAgentKind,
};
use crate::{AiPermissionMode, ElicitationAction};
use netcatty_domain::ai_privacy::AiPrivacyConfig;
use std::{fs, os::unix::fs::PermissionsExt, time::Duration};
use tokio_util::sync::CancellationToken;

fn enabled() -> AiPrivacyConfig {
    AiPrivacyConfig {
        enabled: true,
        redact_private_ips: true,
        patterns: vec!["fixture-name".into()],
        ..Default::default()
    }
}

#[tokio::test]
async fn answer_batch_discovers_late_nested_secrets_and_preserves_question_ids() {
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    bridge.set_policy(Some(enabled())).unwrap();
    let (privacy, _, _) = prepare(bridge, "chat", true, "password=prior-value".into(), None)
        .await
        .unwrap();
    guarded(privacy.clone(), async {
        let raw = json!({
            "1": {"answers":["copied-value prior-value 10.0.0.2","fixture-name"]},
            "fixture-name": ["password=next-value","next-value"],
            "z_credential": {"value":["copied-value"]},
            "regular": [1,true],
            "secret": false
        });
        let masked = protect_answer(raw.clone()).await?;
        assert!(masked.get("fixture-name").is_some());
        assert_eq!(masked["regular"], raw["regular"]);
        assert!(masked["secret"].is_string());
        for value in ["copied-value", "prior-value", "10.0.0.2", "next-value"] {
            assert!(!masked.to_string().contains(value));
        }
        assert_ne!(masked["1"]["answers"][1], "fixture-name");
        assert_eq!(
            privacy
                .transform(PrivacyOperation::Restore, masked["1"].clone())
                .await?,
            raw["1"]
        );
        assert_eq!(protect_answer(masked.clone()).await?, masked);
        Ok(())
    })
    .await
    .unwrap();
}

async fn fixture(acp: bool, retire: bool) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("peer");
    fs::write(&path, include_str!("question_peer.py")).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let command = path.to_str().unwrap();
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    bridge.set_policy(Some(enabled())).unwrap();
    let (privacy, prompt, _) = prepare(bridge.clone(), "chat", true, "fixture-name".into(), None)
        .await
        .unwrap();
    assert_ne!(prompt, "fixture-name");
    let (tx, rx) = async_channel::bounded(8);
    let tx = display_sender(&privacy, tx);
    let cancel = CancellationToken::new();
    let run = guarded(privacy, async {
        if acp {
            run_managed_acp_turn(
                ExternalAgentKind::CodeBuddy,
                AcpRequest {
                    command,
                    args: &["acp"],
                    allow_native_questions: true,
                    cursor_api_key: None,
                    cwd: dir.path(),
                    prompt: &prompt,
                    permission_mode: AiPermissionMode::Auto,
                    mcp_servers: vec![],
                    session_id: None,
                },
                &cancel,
                Some(&tx),
                None,
                None,
            )
            .await
        } else {
            run_managed_codex_turn(
                ExternalAgentKind::CodexAppServer,
                CodexRequest {
                    command,
                    cwd: dir.path(),
                    prompt: &prompt,
                    allow_native_questions: true,
                    permission_mode: AiPermissionMode::Auto,
                    thread_id: None,
                    model: None,
                    system_context: None,
                    mcp_servers: None,
                },
                &cancel,
                Some(&tx),
                None,
            )
            .await
        }
    });
    let answer = async {
        let first = rx.recv().await.unwrap();
        if retire {
            bridge.retire_session("chat");
        }
        match first {
            AiStreamChunk::CodexUserInputRequired {
                questions, respond, ..
            } => {
                let q = &questions[0];
                assert_eq!(q.question, "fixture-name");
                assert_eq!(q.header.as_deref(), Some("fixture-name"));
                assert_eq!(q.options[0].label, "fixture-name");
                assert_eq!(q.options[0].description.as_deref(), Some("fixture-name"));
                respond
                    .try_send(HashMap::from([(
                        "field".into(),
                        vec!["sensitive-entry".into()],
                    )]))
                    .unwrap();
            }
            AiStreamChunk::CodebuddyElicitationRequired {
                message,
                fields,
                respond,
                ..
            } => {
                assert_eq!(message.as_deref(), Some("fixture-name"));
                let choice = fields.iter().find(|f| f.id == "choice").unwrap();
                assert_eq!(choice.title, "choice");
                assert_eq!(choice.options[0].label, "fixture-name");
                assert_eq!(choice.options[0].value, prompt);
                respond
                    .try_send((
                        ElicitationAction::Accept,
                        json!({"x-token":"sensitive-entry","choice":prompt,"q_2":"title-only-private"})
                            .as_object()
                            .cloned(),
                    ))
                    .unwrap();
            }
            _ => panic!("expected interactive event"),
        }
    };
    let (result, ()) =
        tokio::time::timeout(Duration::from_secs(8), async { tokio::join!(run, answer) })
            .await
            .unwrap();
    let wire = fs::read_to_string(dir.path().join("wire")).unwrap();
    assert!(!wire.contains("title-only-private"));
    assert!(!wire.contains("sensitive-entry") && !wire.contains("fixture-name"));
    if retire {
        assert_eq!(result.err().as_deref(), Some(PRIVACY_ERROR));
        assert!(!wire.contains("\"ask\""));
    } else {
        result.unwrap();
        let answer: Value = serde_json::from_str(wire.lines().last().unwrap()).unwrap();
        let value = if acp {
            &answer["result"]["content"]["x-token"]
        } else {
            &answer["result"]["answers"]["field"]["answers"][0]
        };
        assert!(value.as_str().unwrap().starts_with("[NC_"));
    }
}

#[tokio::test]
async fn codex_and_acp_restore_display_but_only_write_protected_answers() {
    fixture(false, false).await;
    fixture(true, false).await;
}

#[tokio::test]
async fn retiring_a_chat_while_a_question_is_visible_blocks_the_wire_reply() {
    fixture(false, true).await;
    fixture(true, true).await;
}

#[tokio::test]
async fn enabling_privacy_during_a_disabled_turn_rejects_late_input() {
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    let (privacy, _, _) = prepare(bridge.clone(), "chat", false, "ok".into(), None)
        .await
        .unwrap();
    guarded(privacy, async {
        let raw = json!({"password":"fixture"});
        assert_eq!(protect_answer(raw.clone()).await?, raw);
        bridge.set_policy(Some(enabled()))?;
        assert_eq!(protect_answer(raw).await.unwrap_err(), PRIVACY_ERROR);
        Ok(())
    })
    .await
    .unwrap();
}
