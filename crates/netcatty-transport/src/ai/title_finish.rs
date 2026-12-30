//! Normalize terminal events without propagating provider-controlled strings.
use super::{AiProviderKind, Value};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TitleFinishReason {
    Stop,
    Length,
    ContentFilter,
    ToolCalls,
    Error,
    #[default]
    Other,
}

impl TitleFinishReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stop => "stop",
            Self::Length => "length",
            Self::ContentFilter => "content-filter",
            Self::ToolCalls => "tool-calls",
            Self::Error => "error",
            Self::Other => "other",
        }
    }

    pub(super) fn observe(&mut self, provider: AiProviderKind, event: &Value) {
        use AiProviderKind::*;
        let raw = match provider {
            OpenAi | OpenAiCompatible => &event["choices"][0]["finish_reason"],
            Anthropic => &event["delta"]["stop_reason"],
            GoogleGemini => &event["candidates"][0]["finishReason"],
        };
        let Some(reason) = raw.as_str() else { return };
        *self = match (provider, reason) {
            (OpenAi | OpenAiCompatible, "length")
            | (Anthropic, "max_tokens" | "model_context_window_exceeded")
            | (GoogleGemini, "MAX_TOKENS") => Self::Length,
            (OpenAi | OpenAiCompatible, "stop")
            | (Anthropic, "end_turn" | "stop_sequence" | "pause_turn")
            | (GoogleGemini, "STOP") => Self::Stop,
            (OpenAi | OpenAiCompatible, "tool_calls" | "function_call")
            | (Anthropic, "tool_use") => Self::ToolCalls,
            (OpenAi | OpenAiCompatible, "content_filter")
            | (Anthropic, "refusal")
            | (
                GoogleGemini,
                "IMAGE_SAFETY" | "RECITATION" | "SAFETY" | "BLOCKLIST" | "PROHIBITED_CONTENT"
                | "SPII",
            ) => Self::ContentFilter,
            (GoogleGemini, "MALFORMED_FUNCTION_CALL") => Self::Error,
            _ => Self::Other,
        };
    }

    pub(super) fn responses(response: &Value) -> Self {
        match response["incomplete_details"]["reason"].as_str() {
            Some("max_output_tokens") => Self::Length,
            Some("content_filter") => Self::ContentFilter,
            Some(_) => Self::Other,
            None => Self::Stop,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn maps_only_provider_specific_reasons_and_ignores_trailing_usage() {
        use AiProviderKind::*;
        let mut reason = TitleFinishReason::default();
        for (provider, event, expected) in [
            (
                OpenAiCompatible,
                json!({"choices":[{"finish_reason":"length"}]}),
                "length",
            ),
            (
                OpenAi,
                json!({"choices":[{"finish_reason":"stop"}]}),
                "stop",
            ),
            (
                OpenAi,
                json!({"choices":[{"finish_reason":"tool_calls"}]}),
                "tool-calls",
            ),
            (
                OpenAi,
                json!({"choices":[{"finish_reason":"MAX_TOKENS"}]}),
                "other",
            ),
            (
                Anthropic,
                json!({"delta":{"stop_reason":"max_tokens"}}),
                "length",
            ),
            (
                Anthropic,
                json!({"delta":{"stop_reason":"model_context_window_exceeded"}}),
                "length",
            ),
            (
                Anthropic,
                json!({"delta":{"stop_reason":"refusal"}}),
                "content-filter",
            ),
            (
                GoogleGemini,
                json!({"candidates":[{"finishReason":"MAX_TOKENS"}]}),
                "length",
            ),
            (
                GoogleGemini,
                json!({"candidates":[{"finishReason":"SAFETY"}]}),
                "content-filter",
            ),
            (
                GoogleGemini,
                json!({"candidates":[{"finishReason":"private text"}]}),
                "other",
            ),
        ] {
            reason.observe(provider, &event);
            reason.observe(provider, &json!({"usage":{"input_tokens":123}}));
            assert_eq!(reason.as_str(), expected);
        }
        for (raw, expected) in [
            ("max_output_tokens", "length"),
            ("content_filter", "content-filter"),
            ("private", "other"),
        ] {
            let reason =
                TitleFinishReason::responses(&json!({"incomplete_details":{"reason":raw}}));
            assert_eq!(reason.as_str(), expected);
        }
    }
}
