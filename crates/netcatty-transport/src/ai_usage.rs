//! Collect each provider's final usage snapshot, then sum completed steps once per turn.
use crate::types::AiProviderKind;
use netcatty_domain::agent_activity::AgentUsage;
use serde_json::Value;

#[derive(Debug, Default)]
pub(super) struct StepUsage {
    latest: Option<AgentUsage>,
    anthropic_fields: serde_json::Map<String, Value>,
}

impl StepUsage {
    pub(super) fn observe(&mut self, provider: AiProviderKind, chunk: &Value) {
        let usage = match provider {
            AiProviderKind::OpenAi | AiProviderKind::OpenAiCompatible => {
                let Some(v) = chunk["usage"].as_object() else {
                    return;
                };
                let get = |key: &str| v.get(key).and_then(Value::as_u64);
                AgentUsage {
                    input_tokens: get("prompt_tokens").unwrap_or_default(),
                    output_tokens: get("completion_tokens").unwrap_or_default(),
                    cached_input_tokens: v
                        .get("prompt_tokens_details")
                        .and_then(|v| v["cached_tokens"].as_u64())
                        .or_else(|| get("prompt_cache_hit_tokens")),
                    reasoning_tokens: v
                        .get("completion_tokens_details")
                        .and_then(|v| v["reasoning_tokens"].as_u64()),
                    ..Default::default()
                }
            }
            AiProviderKind::GoogleGemini => {
                let Some(v) = chunk["usageMetadata"].as_object() else {
                    return;
                };
                let n = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
                AgentUsage {
                    input_tokens: n("promptTokenCount"),
                    output_tokens: n("candidatesTokenCount")
                        .saturating_add(n("thoughtsTokenCount")),
                    reasoning_tokens: Some(n("thoughtsTokenCount")),
                    cached_input_tokens: v.get("cachedContentTokenCount").and_then(Value::as_u64),
                    ..Default::default()
                }
            }
            AiProviderKind::Anthropic => {
                let Some(fields) = chunk["message"]["usage"]
                    .as_object()
                    .or_else(|| chunk["usage"].as_object())
                else {
                    return;
                };
                for (k, v) in fields {
                    if !v.is_null() {
                        self.anthropic_fields.insert(k.clone(), v.clone());
                    }
                }
                let a = &self.anthropic_fields;
                let n = |key: &str| a.get(key).and_then(Value::as_u64).unwrap_or(0);
                let mut input = n("input_tokens");
                let mut output = n("output_tokens");
                if let Some(iterations) = a.get("iterations").and_then(Value::as_array) {
                    if !iterations.iter().any(|r| r["type"] == "fallback_message") {
                        let mut executor = iterations
                            .iter()
                            .filter(|r| {
                                matches!(r["type"].as_str(), Some("message" | "compaction"))
                            })
                            .peekable();
                        if executor.peek().is_some() {
                            (input, output) = executor.fold((0u64, 0u64), |(i, o), r| {
                                (
                                    i.saturating_add(
                                        r["input_tokens"].as_u64().unwrap_or_default(),
                                    ),
                                    o.saturating_add(
                                        r["output_tokens"].as_u64().unwrap_or_default(),
                                    ),
                                )
                            });
                        }
                    }
                }
                AgentUsage {
                    input_tokens: input
                        .saturating_add(n("cache_creation_input_tokens"))
                        .saturating_add(n("cache_read_input_tokens")),
                    output_tokens: output,
                    cached_input_tokens: a.get("cache_read_input_tokens").and_then(Value::as_u64),
                    ..Default::default()
                }
            }
        };
        self.latest = Some(AgentUsage {
            total_tokens: Some(usage.total()),
            estimated: Some(false),
            ..usage
        });
    }

    pub(super) fn finish(&self, total: &mut AgentUsage) -> Option<u64> {
        let step = self.latest?;
        let add_optional = |a: Option<u64>, b: Option<u64>| match (a, b) {
            (Some(a), Some(b)) => Some(a.saturating_add(b)),
            _ => a.or(b),
        };
        total.total_tokens = Some(total.total().saturating_add(step.total()));
        // A partial cache count can't describe the whole turn.
        total.cached_input_tokens = match (total.input_tokens, step.input_tokens) {
            (0, _) => step.cached_input_tokens,
            (_, 0) => total.cached_input_tokens,
            _ => total
                .cached_input_tokens
                .zip(step.cached_input_tokens)
                .map(|(a, b)| a.saturating_add(b)),
        };
        total.input_tokens = total.input_tokens.saturating_add(step.input_tokens);
        total.output_tokens = total.output_tokens.saturating_add(step.output_tokens);
        total.reasoning_tokens = add_optional(total.reasoning_tokens, step.reasoning_tokens);
        total.estimated = Some(false);
        Some(step.input_tokens)
    }
}

#[test]
fn missing_cache_data_is_unknown_even_when_another_step_reports_hits() {
    use serde_json::json;
    for (provider, chunk) in [
        (
            AiProviderKind::GoogleGemini,
            json!({"usageMetadata":{"promptTokenCount":10}}),
        ),
        (
            AiProviderKind::Anthropic,
            json!({"usage":{"input_tokens":10}}),
        ),
    ] {
        let mut step = StepUsage::default();
        step.observe(provider, &chunk);
        let mut total = AgentUsage::default();
        step.finish(&mut total);
        assert_eq!(total.cached_input_tokens, None);
        let mut known = StepUsage::default();
        known.observe(
            AiProviderKind::OpenAi,
            &json!({"usage":{"prompt_tokens":10,"prompt_cache_hit_tokens":5}}),
        );
        known.finish(&mut total);
        assert_eq!(total.cached_input_tokens, None);
        let mut total = AgentUsage::default();
        known.finish(&mut total);
        assert_eq!(total.cached_input_tokens, Some(5));
        step.finish(&mut total);
        assert_eq!(total.cached_input_tokens, None);
    }
}
