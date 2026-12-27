use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedModel {
    pub id: String,
    pub name: Option<String>,
    pub context_window: Option<u64>,
}

pub fn sanitize_context_window_f64(value: f64) -> Option<u64> {
    if !(1.0..=9_007_199_254_740_991.0).contains(&value) || value.fract() != 0.0 {
        return None;
    }
    Some(value as u64)
}

pub fn sanitize_context_window_val(v: &Value) -> Option<u64> {
    if let Some(n) = v.as_f64() {
        return sanitize_context_window_f64(n);
    }
    if let Some(s) = v.as_str() {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Ok(n) = trimmed.parse::<f64>() {
            return sanitize_context_window_f64(n);
        }
    }
    None
}

/// Port of `infrastructure/ai/discoveredModelMetadata.ts:readDiscoveredModelContextWindow`.
pub fn read_discovered_model_context_window(model: &Map<String, Value>) -> Option<u64> {
    let limit_ctx = model
        .get("limit")
        .and_then(Value::as_object)
        .and_then(|limit| limit.get("context"));
    for candidate in [
        model.get("context_length"),
        model.get("context_window"),
        model.get("contextWindow"),
        model.get("context"),
        model.get("max_context_tokens"),
        limit_ctx,
        if model.get("type").and_then(Value::as_str) == Some("model")
            && model.get("id").and_then(Value::as_str).is_some_and(|s| s.starts_with("claude-"))
        {
            model.get("max_input_tokens")
        } else {
            None
        },
        model.get("max_context_window"),
        model.get("maxContextWindow"),
    ] {
        if let Some(cw) = candidate.and_then(sanitize_context_window_val) {
            return Some(cw);
        }
    }
    None
}

/// Port of `components/settings/tabs/ai/modelMetadata.ts:parseFetchedModels`.
pub fn parse_fetched_models(parsed: &Value) -> Vec<FetchedModel> {
    let Some(obj) = parsed.as_object() else {
        return Vec::new();
    };
    let raw_models = obj
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| obj.get("models").and_then(Value::as_array));
    let Some(arr) = raw_models else {
        return Vec::new();
    };
    arr.iter()
        .filter_map(|raw| {
            let m = raw.as_object()?;
            let field = |key: &str| m.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty());
            let slug = field("slug");
            let id = field("id").or(slug)?.to_owned();
            let name = field("name").or_else(|| slug.and_then(|_| field("display_name"))).map(str::to_owned);
            let context_window = read_discovered_model_context_window(m);
            Some(FetchedModel {
                id,
                name,
                context_window,
            })
        })
        .collect()
}

/// Port of `components/settings/tabs/ai/modelMetadata.ts:mergeModelContextWindow`.
pub fn merge_model_context_window(
    current: &BTreeMap<String, u64>,
    model_id: &str,
    context_window: Option<u64>,
) -> BTreeMap<String, u64> {
    let mut next = current.clone();
    if model_id.is_empty() {
        return next;
    }
    if let Some(cw) = context_window.and_then(|v| sanitize_context_window_f64(v as f64)) {
        next.insert(model_id.to_string(), cw);
    }
    next
}

/// Port of `components/settings/tabs/ai/ModelSelector.tsx:buildModelSuggestions`.
pub fn build_model_suggestions(
    preset_models: &[&str],
    fetched_models: &[FetchedModel],
    has_fetched: bool,
    value: &str,
) -> Vec<FetchedModel> {
    let mut order: Vec<String> = Vec::new();
    let mut by_id: HashMap<String, FetchedModel> = HashMap::new();
    for raw in preset_models {
        let id = raw.trim();
        if !id.is_empty() {
            if !by_id.contains_key(id) {
                order.push(id.to_string());
            }
            by_id.insert(
                id.to_string(),
                FetchedModel {
                    id: id.to_string(),
                    name: None,
                    context_window: None,
                },
            );
        }
    }
    if has_fetched {
        for m in fetched_models {
            if !by_id.contains_key(&m.id) {
                order.push(m.id.clone());
            }
            by_id.insert(m.id.clone(), m.clone());
        }
    }
    let all: Vec<FetchedModel> = order
        .into_iter()
        .filter_map(|id| by_id.remove(&id))
        .collect();
    if value.trim().is_empty() {
        return all;
    }
    let q = value.to_ascii_lowercase();
    all.into_iter()
        .filter(|m| {
            m.id.to_ascii_lowercase().contains(&q)
                || m.name
                    .as_deref()
                    .is_some_and(|n| n.to_ascii_lowercase().contains(&q))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSuggestionsEmptyState {
    Loading,
    Error,
    NoMatches,
    LoadPrompt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelSuggestionsFooterState {
    Loading,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelSuggestionsPresentation {
    pub show_suggestions: bool,
    pub empty_state: Option<ModelSuggestionsEmptyState>,
    pub footer_state: Option<ModelSuggestionsFooterState>,
}

/// Port of `components/settings/tabs/ai/ModelSelector.tsx:getModelSuggestionsPresentation`.
pub fn get_model_suggestions_presentation(
    suggestions_len: usize,
    is_loading: bool,
    error: Option<&str>,
    has_fetched: bool,
    has_preset_models: bool,
) -> ModelSuggestionsPresentation {
    if suggestions_len > 0 {
        return ModelSuggestionsPresentation {
            show_suggestions: true,
            empty_state: None,
            footer_state: if is_loading {
                Some(ModelSuggestionsFooterState::Loading)
            } else if error.is_some() {
                Some(ModelSuggestionsFooterState::Error)
            } else {
                None
            },
        };
    }
    if is_loading {
        return ModelSuggestionsPresentation {
            show_suggestions: false,
            empty_state: Some(ModelSuggestionsEmptyState::Loading),
            footer_state: None,
        };
    }
    if error.is_some() {
        return ModelSuggestionsPresentation {
            show_suggestions: false,
            empty_state: Some(ModelSuggestionsEmptyState::Error),
            footer_state: None,
        };
    }
    ModelSuggestionsPresentation {
        show_suggestions: false,
        empty_state: Some(if has_fetched || has_preset_models {
            ModelSuggestionsEmptyState::NoMatches
        } else {
            ModelSuggestionsEmptyState::LoadPrompt
        }),
        footer_state: None,
    }
}

/// Port of `infrastructure/ai/modelDiscoveryHeaders.ts:resolveModelsDiscoveryEndpoint`.
pub fn resolve_models_discovery_endpoint<'a>(
    style: ProviderStyle,
    preset_endpoint: Option<&'a str>,
) -> Option<&'a str> {
    match style {
        ProviderStyle::OpenAi => Some("/models"),
        ProviderStyle::Anthropic => Some("/v1/models"),
        ProviderStyle::Google => preset_endpoint,
    }
}

/// Port of `infrastructure/ai/providerConnectionProbe.ts:resolveProviderProbeEndpoint`.
pub fn resolve_provider_probe_endpoint<'a>(
    style: ProviderStyle,
    preset_endpoint: Option<&'a str>,
) -> Option<&'a str> {
    match style {
        ProviderStyle::Google => Some("/models"),
        _ => resolve_models_discovery_endpoint(style, preset_endpoint),
    }
}

/// Port of `infrastructure/ai/providerConnectionProbe.ts:buildProviderProbeUrl`.
pub fn build_provider_probe_url(base_url: &str, endpoint: &str) -> String {
    let base = base_url.trim().trim_end_matches('/');
    let mut path = if endpoint.starts_with('/') {
        endpoint.to_string()
    } else {
        format!("/{endpoint}")
    };
    let base_ends_v1 = base.as_bytes().last_chunk::<3>().is_some_and(|s| s.eq_ignore_ascii_case(b"/v1"));
    let path_starts_v1 = (path.len() == 3 && path.eq_ignore_ascii_case("/v1"))
        || path.as_bytes().starts_with(b"/v1/") || path.as_bytes().starts_with(b"/V1/");
    if base_ends_v1 && path_starts_v1 {
        let stripped = &path[3..];
        path = if stripped.is_empty() {
            "/".to_string()
        } else {
            stripped.to_string()
        };
    }
    if path.starts_with('/') {
        format!("{base}{path}")
    } else {
        format!("{base}/{path}")
    }
}

/// Port of `infrastructure/ai/modelDiscoveryHeaders.ts:isCustomAnthropicBaseURL`.
pub fn is_custom_anthropic_base_url(base_url: Option<&str>) -> bool {
    let domain = extract_provider_domain(base_url);
    if domain.is_empty() {
        return false;
    }
    let host = domain.split(':').next().unwrap_or(&domain);
    !host.eq_ignore_ascii_case("api.anthropic.com")
}

/// Port of `infrastructure/ai/modelDiscoveryHeaders.ts:buildModelDiscoveryHeaders`.
pub fn build_model_discovery_headers(
    style: ProviderStyle,
    api_key: Option<&str>,
    custom_headers: &BTreeMap<String, String>,
    base_url: Option<&str>,
) -> BTreeMap<String, String> {
    let mut defaults: Vec<(String, String)> = Vec::new();
    if let Some(key) = api_key.filter(|k| !k.is_empty()) {
        match style {
            ProviderStyle::Anthropic => {
                defaults.push(("x-api-key".into(), key.to_string()));
                if is_custom_anthropic_base_url(base_url) {
                    defaults.push(("Authorization".into(), format!("Bearer {key}")));
                }
                defaults.push(("anthropic-version".into(), "2023-06-01".into()));
            }
            ProviderStyle::Google => {
                defaults.push(("x-goog-api-key".into(), key.to_string()));
            }
            ProviderStyle::OpenAi => {
                defaults.push(("Authorization".into(), format!("Bearer {key}")));
            }
        }
    }
    let overridden: HashSet<String> = custom_headers
        .keys()
        .map(|k| k.to_ascii_lowercase())
        .collect();
    let mut result = BTreeMap::new();
    for (k, v) in defaults {
        if !overridden.contains(&k.to_ascii_lowercase()) {
            result.insert(k, v);
        }
    }
    for (k, v) in custom_headers {
        result.insert(k.clone(), v.clone());
    }
    result
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderProbeHealth {
    Ok,
    Warn,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderProbeInputIssue {
    MissingBaseUrl,
    MissingApiKey,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderProbeClassification {
    pub health: ProviderProbeHealth,
    pub latency_ms: u64,
    pub status_code: u16,
    pub model_count: Option<usize>,
    pub error: Option<String>,
}

/// Port of `infrastructure/ai/providerConnectionProbe.ts:validateProviderProbeInputs`.
pub fn validate_provider_probe_inputs(
    base_url: &str,
    api_key: &str,
    provider_id: AiProviderId,
) -> Result<(), ProviderProbeInputIssue> {
    if base_url.trim().is_empty() {
        return Err(ProviderProbeInputIssue::MissingBaseUrl);
    }
    let needs_api_key = provider_id != AiProviderId::Ollama;
    if needs_api_key && api_key.trim().is_empty() {
        return Err(ProviderProbeInputIssue::MissingApiKey);
    }
    Ok(())
}

pub(super) fn count_models_in_payload(data: Option<&str>) -> Option<usize> {
    let text = data?.trim();
    if text.is_empty() {
        return None;
    }
    let parsed: Value = serde_json::from_str(text).ok()?;
    let obj = parsed.as_object()?;
    let arr = obj
        .get("data")
        .and_then(Value::as_array)
        .or_else(|| obj.get("models").and_then(Value::as_array))?;
    let count = arr
        .iter()
        .filter(|raw| {
            raw.as_object().is_some_and(|m| {
                m.get("id").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
                    || m.get("name").and_then(Value::as_str).is_some_and(|s| !s.is_empty())
            })
        })
        .count();
    Some(count)
}

/// Port of `infrastructure/ai/providerConnectionProbe.ts:classifyProviderProbeResponse`.
pub fn classify_provider_probe_response(
    ok: bool,
    status: u16,
    latency_ms: u64,
    data: Option<&str>,
    error: Option<&str>,
    slow_threshold_ms: Option<u64>,
) -> ProviderProbeClassification {
    let slow_threshold = slow_threshold_ms.unwrap_or(3000);
    if status == 404 {
        return ProviderProbeClassification {
            health: ProviderProbeHealth::Warn,
            latency_ms,
            status_code: status,
            model_count: None,
            error: Some(
                error
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Model list not available (HTTP 404)")
                    .to_string(),
            ),
        };
    }
    if !ok || !(200..300).contains(&status) {
        let msg = error
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                if status > 0 {
                    format!("HTTP {status}")
                } else {
                    "Request failed".to_string()
                }
            });
        return ProviderProbeClassification {
            health: ProviderProbeHealth::Error,
            latency_ms,
            status_code: status,
            model_count: None,
            error: Some(msg),
        };
    }
    let Some(model_count) = count_models_in_payload(data) else {
        return ProviderProbeClassification {
            health: ProviderProbeHealth::Warn,
            latency_ms,
            status_code: status,
            model_count: None,
            error: Some("Unexpected response body".to_string()),
        };
    };
    if model_count == 0 || latency_ms >= slow_threshold {
        return ProviderProbeClassification {
            health: ProviderProbeHealth::Warn,
            latency_ms,
            status_code: status,
            model_count: Some(model_count),
            error: error.map(str::to_string),
        };
    }
    ProviderProbeClassification {
        health: ProviderProbeHealth::Ok,
        latency_ms,
        status_code: status,
        model_count: Some(model_count),
        error: None,
    }
}

/// Deterministic state machine for `ModelSelector` discovery (exact parity with
/// `ModelSelector.discovery.test.tsx`).
#[derive(Debug, Clone, Default)]
pub struct ModelDiscoveryState {
    pub discovery_key: String,
    pub models: Vec<FetchedModel>,
    pub is_loading: bool,
    pub error: Option<String>,
    pub has_fetched: bool,
    pub is_open: bool,
    pub highlight: usize,
}

impl ModelDiscoveryState {
    pub fn sync_discovery_key(&mut self, next_key: String) -> bool {
        if self.discovery_key == next_key {
            return false;
        }
        self.discovery_key = next_key;
        self.models.clear();
        self.has_fetched = false;
        self.error = None;
        self.is_loading = false;
        true
    }

    /// True if opening/updating should trigger an automatic discovery fetch.
    pub fn should_auto_fetch(&self, can_fetch: bool) -> bool {
        self.is_open && can_fetch && !self.has_fetched && !self.is_loading && self.error.is_none()
    }

    /// Arrow keys move within the visible suggestion list. Enter selects. Escape closes.
    /// Endpoints other than `/models` (Anthropic `/v1/models`, a Google preset path) use the same list.
    pub fn move_highlight(&mut self, delta: i32, len: usize) {
        if len == 0 {
            self.highlight = 0;
            return;
        }
        let next = self.highlight as i32 + delta;
        self.highlight = next.clamp(0, len as i32 - 1) as usize;
    }

    pub fn take_highlighted<'a>(&mut self, models: &'a [FetchedModel]) -> Option<&'a FetchedModel> {
        let model = models.get(self.highlight)?;
        self.is_open = false;
        Some(model)
    }

    pub fn close_from_escape(&mut self) -> bool {
        if !self.is_open {
            return false;
        }
        self.is_open = false;
        true
    }

    /// Mark an explicit or automatic fetch started; returns the request key for staleness checks.
    pub fn begin_fetch(&mut self, explicit_refresh: bool) -> String {
        if explicit_refresh {
            self.has_fetched = false;
        }
        self.is_loading = true;
        self.error = None;
        self.discovery_key.clone()
    }

    /// Apply a completed HTTP response, dropping stale responses whose key no longer matches.
    pub fn apply_fetch_result(
        &mut self,
        request_key: &str,
        result: Result<Vec<FetchedModel>, String>,
    ) -> bool {
        if self.discovery_key != request_key {
            return false;
        }
        self.is_loading = false;
        match result {
            Ok(mut list) => {
                list.sort_by(|a, b| netcatty_domain::collation::compare(
                    a.name.as_deref().unwrap_or(&a.id),
                    b.name.as_deref().unwrap_or(&b.id),
                ));
                self.models = list;
                self.has_fetched = true;
                self.error = None;
            }
            Err(err) => self.error = Some(err),
        }
        true
    }
}

#[derive(Debug, Clone)]
pub struct HttpGetResponse {
    pub ok: bool,
    pub status: u16,
    pub data: String,
    pub error: Option<String>,
}

pub(super) fn escape_curl_config_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' | '\n' => {}
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

fn curl_proxy_options(
    proxy: &netcatty_transport::http_proxy::HttpNetworkProxyConfig,
    url: &str,
) -> String {
    use netcatty_transport::http_proxy::HttpNetworkProxyMode;
    let direct = || String::from("proxy = \"\"\n");
    match proxy.mode {
        HttpNetworkProxyMode::System => String::new(),
        HttpNetworkProxyMode::Direct => direct(),
        HttpNetworkProxyMode::Custom if proxy.url.trim().is_empty() => direct(),
        HttpNetworkProxyMode::Custom => {
            let target = url::Url::parse(url).ok();
            let host = target.as_ref().and_then(|u| u.host_str()).unwrap_or("");
            let loopback = {
                host.eq_ignore_ascii_case("localhost")
                    || host.ends_with(".localhost")
                    || host
                        .trim_matches(['[', ']'])
                        .parse::<std::net::IpAddr>()
                        .is_ok_and(|ip| ip.is_loopback())
            };
            let mut allow_loopback_proxy = false;
            let mut bypass = Vec::new();
            for rule in proxy
                .bypass
                .split([',', ';'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                if rule.eq_ignore_ascii_case("<local>") {
                    if !host.contains(['.', ':']) {
                        return direct();
                    }
                } else if rule.eq_ignore_ascii_case("<-loopback>") {
                    allow_loopback_proxy = true;
                } else {
                    bypass.push(rule.strip_prefix("*.").unwrap_or(rule));
                }
            }
            if loopback && !allow_loopback_proxy {
                return direct();
            }
            // Override inherited NO_PROXY even for an empty explicit bypass list.
            format!(
                "proxy = {}\nnoproxy = {}\n",
                escape_curl_config_value(&proxy.url),
                escape_curl_config_value(&bypass.join(","))
            )
        }
    }
}

/// Perform an async HTTP(S) GET using OS `curl --config -` so API keys and custom
/// headers are transmitted via stdin and NEVER exposed in process argv.
pub async fn http_get_with_headers(
    url: String,
    headers: BTreeMap<String, String>,
    skip_tls_verify: bool,
) -> HttpGetResponse {
    #[cfg(all(target_os = "macos", feature = "ui-tests", not(test)))]
    let url = crate::upgrade_startup::probe::endpoint(url);
    let proxy = netcatty_transport::http_proxy::global_http_proxy();
    get_with_proxy(url, headers, skip_tls_verify, &proxy).await
}

pub(super) async fn get_with_proxy(
    url: String,
    headers: BTreeMap<String, String>,
    skip_tls_verify: bool,
    proxy: &netcatty_transport::http_proxy::HttpNetworkProxyConfig,
) -> HttpGetResponse {
    request_with_proxy(url, headers, None, skip_tls_verify, proxy).await
}

pub(super) async fn request_with_proxy(
    url: String,
    headers: BTreeMap<String, String>,
    json_body: Option<Value>,
    skip_tls_verify: bool,
    proxy: &netcatty_transport::http_proxy::HttpNetworkProxyConfig,
) -> HttpGetResponse {
    use tokio::io::AsyncWriteExt as _;
    use tokio::process::Command as AsyncCommand;

    const STATUS_MARKER: &str = "__NETCATTY_HTTP_STATUS__:";

    let mut cfg = curl_proxy_options(proxy, &url);
    cfg.push_str(&format!("url = {}\n", escape_curl_config_value(&url)));
    if let Some(body) = json_body {
        cfg.push_str("request = \"POST\"\n");
        cfg.push_str(&format!("data-raw = {}\n", escape_curl_config_value(&body.to_string())));
    } else {
        cfg.push_str("request = \"GET\"\n");
    }
    cfg.push_str("silent\n");
    cfg.push_str("show-error\n");
    cfg.push_str("max-time = 15\n");
    if skip_tls_verify {
        cfg.push_str("insecure\n");
    }
    for (k, v) in &headers {
        let header_line = format!("{k}: {v}");
        cfg.push_str(&format!(
            "header = {}\n",
            escape_curl_config_value(&header_line)
        ));
    }
    cfg.push_str(&format!(
        "write-out = {}\n",
        escape_curl_config_value(&format!("{STATUS_MARKER}%{{http_code}}"))
    ));

    let mut child = match AsyncCommand::new("curl")
        .kill_on_drop(true)
        .arg("--disable")
        .args(["--globoff", "--proto", "=http,https"])
        .arg("--config")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            return HttpGetResponse {
                ok: false,
                status: 0,
                data: String::new(),
                error: Some(format!("HTTP client unavailable: {e}")),
            };
        }
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(cfg.as_bytes()).await;
        let _ = stdin.shutdown().await;
    }

    match child.wait_with_output().await {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            if let Some(pos) = stdout.rfind(STATUS_MARKER) {
                let body = stdout[..pos].to_string();
                let status_str = stdout[pos + STATUS_MARKER.len()..].trim();
                let status = status_str.parse::<u16>().unwrap_or(0);
                let ok = output.status.success() && (200..300).contains(&status);
                let error = if ok {
                    None
                } else if !stderr.is_empty() {
                    Some(stderr)
                } else if status > 0 {
                    Some(format!("HTTP {status}"))
                } else {
                    Some("Request failed".to_string())
                };
                HttpGetResponse {
                    ok,
                    status,
                    data: body,
                    error,
                }
            } else {
                HttpGetResponse {
                    ok: false,
                    status: 0,
                    data: stdout,
                    error: Some(if stderr.is_empty() {
                        "Request failed".to_string()
                    } else {
                        stderr
                    }),
                }
            }
        }
        Err(e) => HttpGetResponse {
            ok: false,
            status: 0,
            data: String::new(),
            error: Some(format!("Request error: {e}")),
        },
    }
}

// ============================================================================
// Per-Window AI Tab Store (hydrated from & persisted to SettingsRuntime)
// ============================================================================

