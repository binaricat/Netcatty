use super::*;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn initializes_pins_redacts_streams_and_enforces_strict_tool_restore() {
        let bridge = Arc::new(InMemoryModelPrivacyBridge::new(
            true,
            vec![Regex::new(r"10\.20\.30\.40").unwrap()],
        ));
        let privacy = initialize_model_privacy(bridge.clone(), "chat-priv-1")
            .await
            .unwrap();
        assert!(privacy.enabled);
        assert_model_privacy_session(bridge.as_ref(), Some("chat-priv-1"))
            .await
            .unwrap();

        let prompt = vec![
            ModelMessage {
                role: "system".into(),
                content: ModelMessageContent::Text("Connect to 10.20.30.40".into()),
            },
            ModelMessage {
                role: "tool".into(),
                content: ModelMessageContent::Parts(vec![json!({
                    "type": "tool-result",
                    "toolCallId": "tc-1",
                    "toolName": "read_attachment",
                    "output": {
                        "type": "json",
                        "value": { "text": "host=10.20.30.40", "base64Data": "aGVsbG8=" }
                    }
                })]),
            },
        ];
        let redacted = redact_model_prompt(&prompt, &privacy, &[]).await.unwrap();
        let ModelMessageContent::Text(sys) = &redacted[0].content else {
            panic!("expected system text");
        };
        assert!(sys.contains("[NC_REDACTED_1]"));
        assert!(!sys.contains("10.20.30.40"));
        let ModelMessageContent::Parts(tool_parts) = &redacted[1].content else {
            panic!("expected tool parts");
        };
        assert!(tool_parts[0]["output"]["value"].get("base64Data").is_none());
        assert_eq!(tool_parts[0]["output"]["value"]["text"], "host=[NC_REDACTED_1]");

        // Stream filter buffers split `[NC_REDACTED_1]` across chunks
        let mut filter = ModelPrivacyStreamFilter::new(privacy.clone());
        let a = filter.on_text_delta("s1", "Ping [NC_REDA").await.unwrap();
        assert_eq!(a, "Ping ");
        let b = filter.on_text_delta("s1", "CTED_1] done").await.unwrap();
        assert_eq!(b, "10.20.30.40 done");

        // Tool call restoreStrict restores known token & blocks unknown token
        let ok_args = filter
            .restore_tool_call_input(r#"{"command":"ping [NC_REDACTED_1]"}"#)
            .await
            .unwrap();
        assert!(ok_args.contains("10.20.30.40"));
        let err = filter
            .restore_tool_call_input(r#"{"command":"ping [NC_UNKNOWN_99]"}"#)
            .await
            .unwrap_err();
        assert_eq!(err, PRIVACY_ERROR);

        // Policy switch mid-session fails closed
        bridge.set_enabled(false);
        assert_eq!(
            assert_model_privacy_session(bridge.as_ref(), Some("chat-priv-1"))
                .await
                .unwrap_err(),
            PRIVACY_ERROR
        );
    }

    #[tokio::test]
    async fn rejects_binary_attachments_and_signed_reasoning_with_private_text() {
        let bridge = Arc::new(InMemoryModelPrivacyBridge::new(
            true,
            vec![Regex::new(r"10\.99\.88\.77").unwrap()],
        ));
        let privacy = initialize_model_privacy(bridge, "chat-priv-2")
            .await
            .unwrap();

        let binary_msg = vec![ModelMessage {
            role: "user".into(),
            content: ModelMessageContent::Parts(vec![json!({
                "type": "file",
                "mediaType": "image/png",
                "data": { "type": "data", "data": "iVBORw==" }
            })]),
        }];
        assert_eq!(
            redact_model_prompt(&binary_msg, &privacy, &[])
                .await
                .unwrap_err(),
            BINARY_ERROR
        );

        let signed_msg = vec![ModelMessage {
            role: "assistant".into(),
            content: ModelMessageContent::Parts(vec![json!({
                "type": "reasoning",
                "text": "Internal host 10.99.88.77",
                "providerOptions": { "anthropic": { "signature": "sig-abc" } }
            })]),
        }];
        assert_eq!(
            redact_model_prompt(&signed_msg, &privacy, &[])
                .await
                .unwrap_err(),
            SIGNED_REASONING_ERROR
        );
    }
}
