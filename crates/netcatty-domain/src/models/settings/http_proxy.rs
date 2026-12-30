/// Port of `domain/httpNetworkProxy.ts:sanitizeProxyUrl` — strips `user:pass@` userinfo
/// so proxy passwords are never persisted in plaintext settings.
pub fn sanitize_proxy_url(proxy_url: &str) -> String {
    let trimmed = proxy_url.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let (scheme_prefix, rest) = match trimmed.find("://") {
        Some(idx) => {
            let scheme = &trimmed[..idx];
            if !scheme.is_empty()
                && scheme
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
            {
                (&trimmed[..idx + 3], &trimmed[idx + 3..])
            } else {
                ("", trimmed)
            }
        }
        None => ("", trimmed),
    };
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    if let Some(at_pos) = authority.rfind('@') {
        format!(
            "{scheme_prefix}{}{}",
            &authority[at_pos + 1..],
            &rest[authority_end..]
        )
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn normalize_proxy(value: &serde_json::Value) -> serde_json::Value {
    let field = |name: &str| value[name].as_str().unwrap_or_default().trim();
    let mode = match field("mode") {
        "direct" => "direct",
        "custom" => "custom",
        _ => "system",
    };
    let url = if mode == "custom" {
        sanitize_proxy_url(field("url"))
    } else {
        String::new()
    };
    let bypass = if mode == "custom" && !field("bypass").is_empty() {
        field("bypass")
    } else {
        "<local>"
    };
    serde_json::json!({"mode":mode,"url":url,"bypass":bypass})
}
