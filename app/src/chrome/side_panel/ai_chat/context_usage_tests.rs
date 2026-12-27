use super::*;

fn pending(raw: u64) -> AiStreamChunk {
    AiStreamChunk::ContextSnapshot {
        input: raw,
        window: 8192,
    }
}

fn delta(estimated: u64, tool_step: bool) -> AiStreamChunk {
    AiStreamChunk::ContextDelta {
        estimated,
        tool_step,
    }
}

#[::core::prelude::v1::test]
fn context_reading_tracks_measured_input_trims_tools_and_cancel() {
    let mut reading = Reading::default();
    let first = AiTokenUsage {
        input_tokens: 800,
        output_tokens: 80,
        reasoning_tokens: Some(50),
        ..Default::default()
    };
    reading.observe(&pending(1000), None);
    reading.observe(
        &AiStreamChunk::Usage {
            turn: first,
            step_input_tokens: 800,
        },
        None,
    );
    assert_eq!(reading.used, None);
    reading.observe(&delta(152, true), None);
    assert_eq!(reading.used, Some(952));
    reading.observe(&pending(1560), Some(first));
    assert_eq!(reading.used, Some(952));
    reading.observe(&pending(640), Some(first));
    reading.observe(&delta(50, false), Some(first));
    assert_eq!(reading.used, Some(490));
    reading.observe(&pending(100), None);
    reading.observe(&delta(7, false), None);
    assert_eq!(reading.used, Some(7));
    reading.observe(&pending(320), None);
    reading.observe(&AiStreamChunk::Error("aborted".into()), None);
    reading.observe(&delta(16, false), None);
    assert_eq!(reading.used, Some(7));
    let total = AiTokenUsage {
        input_tokens: 1800,
        output_tokens: 120,
        reasoning_tokens: Some(55),
        ..Default::default()
    };
    reading.observe(&pending(950), Some(first));
    reading.observe(
        &AiStreamChunk::Usage {
            turn: total,
            step_input_tokens: 1000,
        },
        Some(first),
    );
    reading.observe(&delta(17, false), Some(first));
    assert_eq!(reading.used, Some(1035));
}

#[::core::prelude::v1::test]
fn context_reading_estimates_visible_text_when_reasoning_is_opaque() {
    let mut reading = Reading::default();
    reading.observe(&pending(300), None);
    reading.observe(&AiStreamChunk::ReasoningDelta("opaque".into()), None);
    let usage = AiTokenUsage {
        input_tokens: 234,
        output_tokens: 150,
        ..Default::default()
    };
    reading.observe(
        &AiStreamChunk::Usage {
            turn: usage,
            step_input_tokens: 234,
        },
        None,
    );
    reading.observe(&delta(8, false), None);
    assert_eq!(reading.used, Some(242));
}

#[::core::prelude::v1::test]
fn context_reading_capacity_updates_and_model_round_trip_does_not_restore_stale_values() {
    let mut rt = LiveAiPanelRuntime::default();
    rt.providers = parse_configured_providers(&[serde_json::json!({
        "id":"p", "providerId":"openai-compatible", "enabled":true,
        "contextWindow":34567, "modelContextWindows":{"sample":3000},
        "baseUrl":"http://example.invalid/v1", "defaultModel":"sample"
    })]);
    rt.selected_provider_id = Some("p".into());
    rt.selected_model_id = "sample".into();
    let provider = rt.active_provider().unwrap().clone();
    rt.begin_context_reading(&provider, "sample");
    let reading = rt.reply.context_usage.as_mut().unwrap();
    reading.observe(&pending(1000), None);
    reading.observe(&delta(25, false), None);
    assert_eq!(rt.visible_usage(), Some((1025, 34567)));
    rt.providers[0].config.context_window = None;
    rt.invalidate_changed_reading();
    assert_eq!(rt.visible_usage(), Some((1025, 3000)));
    rt.selected_model_id = "other".into();
    rt.invalidate_changed_reading();
    rt.selected_model_id = "sample".into();
    rt.invalidate_changed_reading();
    assert_eq!(rt.visible_usage(), None);
}
