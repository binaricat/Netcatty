//! Pure model-probe response handling, matching providerConnectionProbe.ts.
use super::*;
use regex::Regex;
use std::sync::LazyLock;

fn nonempty(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|s| !s.is_empty())
}

fn normalized_id(id: &str, style: ProviderStyle) -> &str {
    if style == ProviderStyle::Google {
        id.strip_prefix("models/").unwrap_or(id)
    } else {
        id
    }
}

pub(super) fn catalog_match(
    data: &str,
    model: &str,
    style: ProviderStyle,
) -> (bool, Option<usize>) {
    let Ok(payload) = serde_json::from_str::<Value>(data) else {
        return (false, None);
    };
    let Some(entries) = payload["data"]
        .as_array()
        .or_else(|| payload["models"].as_array())
    else {
        return (false, None);
    };
    let target = normalized_id(model.trim(), style);
    let mut found = false;
    let mut count = 0;
    for entry in entries {
        // An explicit ID takes precedence over a human-readable display name.
        if let Some(id) = nonempty(&entry["id"]).or_else(|| nonempty(&entry["name"])) {
            count += 1;
            found |= !target.is_empty() && normalized_id(id, style) == target;
        }
    }
    (found, Some(count))
}

fn concise(text: &str) -> String {
    // Electron measures UTF-16 code units. Stop early on large proxy error bodies.
    let mut output = String::new();
    let mut units = 0;
    let mut prefix_end = 0;
    let mut space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            space = !output.is_empty();
            continue;
        }
        units += usize::from(space) + ch.len_utf16();
        if units > 160 {
            output.truncate(prefix_end);
            output.push_str("...");
            break;
        }
        if space {
            output.push(' ');
            space = false;
        }
        output.push(ch);
        if units <= 157 {
            prefix_end = output.len();
        }
    }
    output
}

fn html(body: &str) -> bool {
    let start = body.trim_start();
    ["<!doctype html", "<html", "<head", "<body"]
        .iter()
        .any(|tag| {
            start
                .get(..tag.len())
                .is_some_and(|s| s.eq_ignore_ascii_case(tag))
        })
}

fn json_error(data: &str, require_error: bool) -> Option<String> {
    let body: Value = serde_json::from_str(data).ok()?;
    let fields = ["error", "message", "detail"];
    fields
        .into_iter()
        .take(if require_error { 1 } else { 3 })
        .find_map(|key| {
            let value = body.get(key)?;
            nonempty(value)
                .or_else(|| {
                    ["message", "detail", "error", "type"]
                        .into_iter()
                        .find_map(|key| nonempty(&value[key]))
                })
                .map(concise)
        })
}

pub(super) fn has_embedded_error(data: &str) -> bool {
    json_error(data, true).is_some()
}

fn failure_detail(resp: &HttpGetResponse) -> String {
    if let Some(message) = resp.error.as_deref().filter(|s| !s.trim().is_empty()) {
        return concise(message);
    }
    if let Some(message) = json_error(&resp.data, false) {
        return message;
    }
    let status = resp.status;
    if !resp.data.trim().is_empty() && !html(&resp.data) {
        let plain = concise(&resp.data);
        if status != 0 && !plain.contains(&status.to_string()) {
            return concise(&format!("HTTP {status}: {plain}"));
        }
        return plain;
    }
    if status == 0 {
        "Request failed".into()
    } else {
        format!("HTTP {status}")
    }
}

pub(super) fn model_result(
    resp: &HttpGetResponse,
    latency_ms: u64,
    count: Option<usize>,
) -> ProviderProbeClassification {
    let error = if !resp.ok || !(200..300).contains(&resp.status) {
        Some(failure_detail(resp))
    } else if html(&resp.data) {
        Some("Unexpected HTML response".into())
    } else {
        json_error(&resp.data, true)
    };
    ProviderProbeClassification {
        health: if error.is_some() {
            ProviderProbeHealth::Error
        } else if latency_ms >= 3000 {
            ProviderProbeHealth::Warn
        } else {
            ProviderProbeHealth::Ok
        },
        latency_ms,
        status_code: resp.status,
        model_count: count.filter(|n| *n > 0),
        error,
    }
}

pub(super) fn unsupported_tokens(resp: &HttpGetResponse) -> bool {
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i-u)\bmax_tokens\b").unwrap());
    static MISSING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i-u)model_not_found|model\b(?u:[^.\n]*)\b(?:not found|does not exist)")
            .unwrap()
    });
    static UNSUPPORTED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i-u)\b(?:max_completion_tokens|unsupported|not supported|unrecognized|invalid)\b",
        )
        .unwrap()
    });
    let text = format!(
        "{}\n{}",
        resp.error.as_deref().unwrap_or_default(),
        resp.data
    );
    TOKENS.is_match(&text) && !MISSING.is_match(&text) && UNSUPPORTED.is_match(&text)
}

#[cfg(test)]
#[path = "model_probe_result_tests.rs"]
mod tests;
