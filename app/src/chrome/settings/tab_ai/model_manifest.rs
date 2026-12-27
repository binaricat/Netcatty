//! The ordinary model catalog is authoritative. Some OpenAI-compatible gateways
//! expose context sizes only in a second, optional Codex representation.
use super::*;

pub(super) fn catalog_payload(response: HttpGetResponse) -> Result<Value, String> {
    if !response.ok {
        let detail = response.error.filter(|s| !s.is_empty()).unwrap_or_else(|| {
            if response.status == 0 {
                "unknown error".into()
            } else {
                format!("HTTP {}", response.status)
            }
        });
        return Err(format!("Failed to fetch models ({detail})"));
    }
    serde_json::from_str(&response.data).map_err(|err| format!("Failed to parse response ({err})"))
}

fn supplemental_url(
    style: ProviderStyle,
    url: &str,
    data: &Value,
    rows: &[FetchedModel],
) -> Option<String> {
    if style != ProviderStyle::OpenAi
        || !rows.iter().any(|row| row.context_window.is_none())
        || !data["data"].as_array()?.iter().any(|m| {
            m["object"] == "model" && m["type"] == "model" && m["display_name"].is_string()
        })
    {
        return None;
    }
    let mut endpoint = url::Url::parse(url).ok()?;
    let mut replaced = false;
    let mut query: Vec<_> = endpoint
        .query_pairs()
        .filter_map(|(k, v)| {
            if k != "format" {
                return Some((k.into_owned(), v.into_owned()));
            }
            if replaced {
                return None;
            }
            replaced = true;
            Some((k.into_owned(), "codex".to_owned()))
        })
        .collect();
    if !replaced {
        query.push(("format".to_owned(), "codex".to_owned()));
    }
    endpoint.query_pairs_mut().clear().extend_pairs(query);
    Some(endpoint.into())
}

fn fill_missing_windows(rows: &mut [FetchedModel], manifest: &Value) {
    if !manifest["models"].is_array() {
        return;
    }
    let limits: HashMap<_, _> = parse_fetched_models(manifest)
        .into_iter()
        .map(|model| (model.id, model.context_window))
        .collect();
    for row in rows.iter_mut().filter(|m| m.context_window.is_none()) {
        row.context_window = limits.get(&row.id).copied().flatten();
    }
}

pub(crate) async fn fetch_discovered_models(
    url: String,
    headers: BTreeMap<String, String>,
    style: ProviderStyle,
    skip_tls: bool,
) -> Result<Vec<FetchedModel>, String> {
    let proxy = netcatty_transport::http_proxy::global_http_proxy();
    let data = catalog_payload(
        discovery::get_with_proxy(url.clone(), headers.clone(), skip_tls, &proxy).await,
    )?;
    let mut rows = parse_fetched_models(&data);
    if let Some(target) = supplemental_url(style, &url, &data, &rows) {
        let fetch = discovery::get_with_proxy(target, headers, skip_tls, &proxy);
        if let Ok(response) = tokio::time::timeout(Duration::from_secs(5), fetch).await {
            if let Ok(manifest) = catalog_payload(response) {
                fill_missing_windows(&mut rows, &manifest);
            }
        }
    }
    Ok(rows)
}

#[cfg(test)]
#[path = "model_manifest_tests.rs"]
mod tests;
