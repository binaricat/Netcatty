use super::*;
use netcatty_domain::ai_privacy::AiPrivacyConfig;

#[tokio::test]
async fn external_fields_share_aliases_and_stream_restores_fragmented_values() {
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    bridge
        .set_policy(Some(AiPrivacyConfig {
            enabled: true,
            redact_private_ips: true,
            patterns: vec!["fixture-name".into()],
            ..Default::default()
        }))
        .unwrap();
    let (privacy, prompt, system) = prepare(
        bridge.clone(),
        "chat",
        true,
        "fixture-name 10.0.0.12 fixture-password".into(),
        Some("password=fixture-password".into()),
    )
    .await
    .unwrap();
    for text in [&prompt, system.as_ref().unwrap()] {
        assert!(
            !text.contains("fixture-name")
                && !text.contains("10.0.0.12")
                && !text.contains("fixture-password"),
            "{text}"
        );
    }
    let (tx, rx) = async_channel::unbounded();
    let model = display_sender(&privacy, tx);
    for byte in prompt.bytes() {
        model
            .send(AiStreamChunk::TextDelta((byte as char).to_string()))
            .await
            .unwrap();
    }
    model.send(AiStreamChunk::Done).await.unwrap();
    let mut restored = String::new();
    while let Ok(row) = rx.recv().await {
        match row {
            AiStreamChunk::TextDelta(text) => restored.push_str(&text),
            AiStreamChunk::Done => break,
            _ => panic!("unexpected privacy stream event"),
        }
    }
    assert_eq!(restored, "fixture-name 10.0.0.12 fixture-password");
    let result = guarded(privacy, async {
        bridge.set_policy(None)?;
        check_handoff().await
    })
    .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn disabled_policy_is_pinned_until_prompt_handoff() {
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    let (privacy, prompt, _) = prepare(bridge.clone(), "chat", false, "original".into(), None)
        .await
        .unwrap();
    assert_eq!(prompt, "original");
    bridge
        .set_policy(Some(AiPrivacyConfig {
            enabled: true,
            ..Default::default()
        }))
        .unwrap();
    assert!(guarded(privacy, async { Ok(()) }).await.is_err());
}

#[tokio::test]
async fn scoped_ipv6_overlap_and_fallback_history_round_trip_once() {
    let bridge = Arc::new(PolicyModelPrivacyBridge::new());
    bridge
        .set_policy(Some(AiPrivacyConfig {
            enabled: true,
            redact_private_ips: true,
            patterns: vec!["node-10".into(), r"\d+".into()],
            ..Default::default()
        }))
        .unwrap();
    let original = "node-10.0.0.5 [fe80::1%en0]:443 [2001:db8::3] ::ffff:10.0.0.3 fixture-password";
    let (p, masked, _, history) = prepare_with_history(
        bridge,
        "ipv6-test",
        true,
        original.into(),
        None,
        Some("password=fixture-password".into()),
    )
    .await
    .unwrap();
    for raw in [
        "node",
        "fe80",
        "en0",
        "2001",
        "ffff",
        "fixture-password",
        "443",
    ] {
        assert!(!masked.contains(raw), "{masked}");
    }
    assert!(!history.unwrap().contains("fixture-password"));
    assert_eq!(
        p.transform(PrivacyOperation::RestoreStrict, json!(masked))
            .await
            .unwrap(),
        json!(original)
    );
}
