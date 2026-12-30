use super::*;

/// A null body denotes Google's metadata GET. All other requests are JSON POSTs.
/// If Ollama lacks /api/show, invoke this again with OpenAi to probe its proxy.
/// Only set retry for a chat endpoint rejecting max_tokens.
#[allow(clippy::too_many_arguments)]
pub(super) fn model_probe_target(
    id: AiProviderId,
    style: ProviderStyle,
    format: OpenAiApiFormat,
    base: &str,
    model: &str,
    key: &str,
    custom: &BTreeMap<String, String>,
    retry: bool,
) -> (String, BTreeMap<String, String>, Value) {
    let model = model.trim();
    let style = resolve_provider_style(id, Some(style), Some(model));
    let format = resolve_openai_api(id, Some(format), Some(model));
    let base = if id == AiProviderId::OpencodeGo {
        match style {
            ProviderStyle::Anthropic => "https://opencode.ai/inference/go/anthropic/v1",
            ProviderStyle::Google => "https://opencode.ai/inference/go/google/v1beta",
            ProviderStyle::OpenAi => provider_preset(id).default_base_url,
        }
    } else {
        base.trim().trim_end_matches('/')
    };
    let parsed = url::Url::parse(base).ok();
    let mut headers = build_model_discovery_headers(
        style,
        Some(key),
        custom,
        parsed.as_ref().map(|url| url.as_str()),
    );
    let mut default_header = |name: &str, value: &str| {
        if !headers.keys().any(|k| k.eq_ignore_ascii_case(name)) {
            headers.insert(name.to_owned(), value.to_owned());
        }
    };
    if parsed
        .as_ref()
        .and_then(|u| u.host_str())
        .is_some_and(|host| host == "opencode.ai" || host.ends_with(".opencode.ai"))
    {
        default_header("x-opencode-session", "netcatty-connection-probe");
        default_header("User-Agent", "Netcatty-AI/1.0");
    }
    if style == ProviderStyle::Google {
        let segment = encode_model_segment(model.strip_prefix("models/").unwrap_or(model));
        return (format!("{base}/models/{segment}"), headers, Value::Null);
    }
    default_header("Content-Type", "application/json");
    let endpoint = if style == ProviderStyle::Anthropic {
        default_header("anthropic-version", "2023-06-01");
        let bare = parsed
            .as_ref()
            .map_or(!base.contains('/'), |u| matches!(u.path(), "" | "/"));
        if bare || base == "https://ark.cn-beijing.volces.com/api/plan" {
            "v1/messages"
        } else {
            "messages"
        }
    } else if id == AiProviderId::Ollama && !retry {
        let normalized = normalize_ollama_sdk_base_url(base);
        let root = normalized
            .rsplit_once('/')
            .filter(|(_, path)| path.eq_ignore_ascii_case("v1") || path.eq_ignore_ascii_case("api"))
            .map_or(normalized.as_str(), |(root, _)| root);
        return (format!("{root}/api/show"), headers, json!({"name": model}));
    } else if format == OpenAiApiFormat::Responses {
        return (
            format!("{base}/responses"),
            headers,
            json!({"model": model, "input": "hi", "max_output_tokens": 16}),
        );
    } else {
        "chat/completions"
    };

    let mut body = json!({"model": model, "messages": [{"role": "user", "content": "hi"}]});
    if style == ProviderStyle::OpenAi && retry {
        body["max_completion_tokens"] = json!(16);
    } else {
        body["max_tokens"] = json!(1);
    }
    (format!("{base}/{endpoint}"), headers, body)
}

// Match encodeURIComponent, including embedded slashes and UTF-8 bytes.
fn encode_model_segment(model: &str) -> String {
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(model.len());
    for byte in model.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 15) as usize] as char);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    include!("model_probe_target_tests.rs");
}
