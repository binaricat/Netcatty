use super::*;

/// Port of `infrastructure/ai/types.ts:ProviderAdvancedParams`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProviderAdvancedParams {
    pub max_tokens: Option<u32>,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub frequency_penalty: Option<f64>,
    pub presence_penalty: Option<f64>,
    pub reasoning_effort: Option<String>,
}

impl ProviderAdvancedParams {
    pub fn is_empty(&self) -> bool {
        self.max_tokens.is_none()
            && self.temperature.is_none()
            && self.top_p.is_none()
            && self.frequency_penalty.is_none()
            && self.presence_penalty.is_none()
            && self.reasoning_effort.is_none()
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        if let Some(v) = self.max_tokens {
            m.insert("maxTokens".into(), json!(v));
        }
        if let Some(v) = self.temperature {
            m.insert("temperature".into(), json!(v));
        }
        if let Some(v) = self.top_p {
            m.insert("topP".into(), json!(v));
        }
        if let Some(v) = self.frequency_penalty {
            m.insert("frequencyPenalty".into(), json!(v));
        }
        if let Some(v) = self.presence_penalty {
            m.insert("presencePenalty".into(), json!(v));
        }
        if let Some(ref v) = self.reasoning_effort {
            m.insert("reasoningEffort".into(), json!(v));
        }
        Value::Object(m)
    }

    pub fn from_json(v: &Value) -> Self {
        Self {
            max_tokens: v.get("maxTokens").and_then(Value::as_u64).map(|n| n as u32),
            temperature: v.get("temperature").and_then(Value::as_f64),
            top_p: v.get("topP").and_then(Value::as_f64),
            frequency_penalty: v.get("frequencyPenalty").and_then(Value::as_f64),
            presence_penalty: v.get("presencePenalty").and_then(Value::as_f64),
            reasoning_effort: v
                .get("reasoningEffort")
                .and_then(Value::as_str)
                .map(str::to_string),
        }
    }
}

/// Port of `infrastructure/ai/types.ts:ProviderConfig` (all official fields).
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderConfig {
    pub id: String,
    pub provider_id: AiProviderId,
    pub sponsor_id: Option<String>,
    pub name: String,
    pub style: Option<ProviderStyle>,
    pub openai_api: Option<OpenAiApiFormat>,
    pub icon_id: Option<String>,
    pub icon_data_url: Option<String>,
    pub api_key: Option<String>, // stored encrypted with `enc:v1:` prefix
    pub base_url: Option<String>,
    pub default_model: Option<String>,
    pub custom_headers: Option<BTreeMap<String, String>>, // values encrypted with `enc:v1:`
    pub enabled: bool,
    pub skip_tls_verify: bool,
    pub context_window: Option<u64>,
    pub model_context_windows: BTreeMap<String, u64>,
    pub advanced_params: Option<ProviderAdvancedParams>,
}

// Compare origins, not URL strings: adding a path or spelling :443 explicitly
// must not turn a built-in service into a custom TLS destination.
pub(super) fn custom_tls_base(id: AiProviderId, base: &str) -> bool {
    let Ok(url) = url::Url::parse(base.trim()) else { return false; };
    id != AiProviderId::OpencodeGo && url.scheme() == "https"
        && url.username().is_empty() && url.password().is_none()
        && url.query().is_none() && url.fragment().is_none()
        && url.host_str().is_some_and(|host| !host.ends_with('.') && host != "ollama.com")
        && !AiProviderId::ALL.iter().any(|&preset| {
            url::Url::parse(provider_preset(preset).default_base_url)
                .is_ok_and(|default| default.origin() == url.origin())
        })
}

impl ProviderConfig {
    pub(crate) fn tls_exception_base(&self) -> Option<String> {
        let base = self.base_url.as_deref()?;
        if !self.skip_tls_verify || !custom_tls_base(self.provider_id, base) { return None; }
        Some(if self.provider_id == AiProviderId::Ollama {
            normalize_ollama_sdk_base_url(base)
        } else { base.to_owned() })
    }

    pub fn sponsor_key(&self) -> &str {
        self.sponsor_id.as_deref().unwrap_or(self.provider_id.as_str())
    }

    pub fn model_defaults(&self) -> Vec<String> {
        sponsors::models(self.provider_id, self.sponsor_id.as_deref())
    }

    pub fn from_preset(id: String, provider_id: AiProviderId) -> Self {
        let preset = provider_preset(provider_id);
        Self {
            id,
            provider_id,
            sponsor_id: None,
            name: preset.name.to_string(),
            style: None,
            openai_api: None,
            icon_id: None,
            icon_data_url: None,
            api_key: None,
            base_url: if preset.default_base_url.is_empty() {
                None
            } else {
                Some(preset.default_base_url.to_string())
            },
            default_model: None,
            custom_headers: None,
            enabled: false,
            skip_tls_verify: false,
            context_window: None,
            model_context_windows: BTreeMap::new(),
            advanced_params: None,
        }
    }

    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), json!(self.id));
        if let Some(ref key) = self.sponsor_id {
            m.insert("sponsorId".into(), json!(key));
        }
        m.insert("providerId".into(), json!(self.provider_id.as_str()));
        m.insert("name".into(), json!(self.name));
        if let Some(style) = self.style {
            m.insert("style".into(), json!(style.as_str()));
        }
        if let Some(api) = self.openai_api {
            m.insert("openaiApi".into(), json!(api.as_str()));
        }
        if let Some(ref icon_id) = self.icon_id {
            m.insert("iconId".into(), json!(icon_id));
        }
        if let Some(ref icon_data_url) = self.icon_data_url {
            m.insert("iconDataUrl".into(), json!(icon_data_url));
        }
        if let Some(ref api_key) = self.api_key {
            m.insert("apiKey".into(), json!(api_key));
        }
        if let Some(ref base_url) = self.base_url {
            m.insert("baseURL".into(), json!(base_url));
        }
        if let Some(ref default_model) = self.default_model {
            m.insert("defaultModel".into(), json!(default_model));
        }
        if let Some(ref headers) = self.custom_headers {
            let hmap: Map<String, Value> = headers
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone())))
                .collect();
            m.insert("customHeaders".into(), Value::Object(hmap));
        }
        m.insert("enabled".into(), json!(self.enabled));
        if self.skip_tls_verify {
            m.insert("skipTLSVerify".into(), json!(true));
        }
        if let Some(cw) = self.context_window {
            m.insert("contextWindow".into(), json!(cw));
        }
        if !self.model_context_windows.is_empty() {
            let cw_map: Map<String, Value> = self
                .model_context_windows
                .iter()
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            m.insert("modelContextWindows".into(), Value::Object(cw_map));
        }
        if let Some(ref ap) = self.advanced_params {
            if !ap.is_empty() {
                m.insert("advancedParams".into(), ap.to_json());
            }
        }
        Value::Object(m)
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let id = v.get("id").and_then(Value::as_str)?.to_string();
        let pid_raw = v
            .get("providerId")
            .or_else(|| v.get("providerType"))
            .and_then(Value::as_str)
            .unwrap_or("custom");
        let provider_id = AiProviderId::from_wire(pid_raw);
        let preset = provider_preset(provider_id);
        let name = v
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(preset.name)
            .to_string();
        let style = v
            .get("style")
            .and_then(Value::as_str)
            .and_then(ProviderStyle::from_wire);
        let openai_api = v
            .get("openaiApi")
            .and_then(Value::as_str)
            .map(OpenAiApiFormat::from_wire);
        let icon_id = v
            .get("iconId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let icon_data_url = v
            .get("iconDataUrl")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let api_key = v
            .get("apiKey")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let base_url = v
            .get("baseURL")
            .or_else(|| v.get("baseUrl"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        let default_model = v
            .get("defaultModel")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| {
                v.get("models")
                    .and_then(Value::as_array)
                    .and_then(|arr| arr.first())
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            });
        let custom_headers = v.get("customHeaders").and_then(Value::as_object).map(|obj| {
            obj.iter()
                .filter_map(|(k, val)| val.as_str().map(|s| (k.clone(), s.to_string())))
                .collect::<BTreeMap<String, String>>()
        });
        let enabled = v.get("enabled").and_then(Value::as_bool).unwrap_or(false);
        let skip_tls_verify = v
            .get("skipTLSVerify")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let context_window = v.get("contextWindow").and_then(sanitize_context_window_val);
        let model_context_windows = v
            .get("modelContextWindows")
            .and_then(Value::as_object)
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, val)| {
                        sanitize_context_window_val(val).map(|cw| (k.clone(), cw))
                    })
                    .collect::<BTreeMap<String, u64>>()
            })
            .unwrap_or_default();
        let advanced_params = v
            .get("advancedParams")
            .map(ProviderAdvancedParams::from_json)
            .filter(|ap| !ap.is_empty());

        Some(Self {
            id,
            provider_id,
            sponsor_id: v.get("sponsorId").and_then(Value::as_str).map(str::to_owned),
            name,
            style,
            openai_api,
            icon_id,
            icon_data_url,
            api_key,
            base_url,
            default_model,
            custom_headers,
            enabled,
            skip_tls_verify,
            context_window,
            model_context_windows,
            advanced_params,
        })
    }

    pub fn to_local_summary(&self) -> LocalAiProvider {
        let model = self.default_model.clone().unwrap_or_default();
        LocalAiProvider {
            id: self.id.clone(),
            provider_type: self.provider_id.as_str().to_string(),
            name: self.name.clone(),
            api_key: self.api_key.clone().unwrap_or_default(),
            base_url: self.base_url.clone().unwrap_or_default(),
            model,
            enabled: self.enabled,
        }
    }
}

pub fn resolve_provider_model_protocol(
    provider_id: AiProviderId,
    model_id: Option<&str>,
) -> Option<FixedModelProtocol> {
    let preset = provider_preset(provider_id);
    if !preset.fixed_protocol {
        return None;
    }
    if let Some(mid) = model_id {
        if let Some((_, proto)) = preset.model_protocols.iter().find(|(m, _)| *m == mid) {
            return Some(*proto);
        }
    }
    Some(FixedModelProtocol::Chat)
}

pub fn resolve_provider_style(
    provider_id: AiProviderId,
    style: Option<ProviderStyle>,
    model_id: Option<&str>,
) -> ProviderStyle {
    if let Some(fixed) = resolve_provider_model_protocol(provider_id, model_id) {
        return match fixed {
            FixedModelProtocol::Messages => ProviderStyle::Anthropic,
            FixedModelProtocol::Google => ProviderStyle::Google,
            FixedModelProtocol::Chat | FixedModelProtocol::Responses => ProviderStyle::OpenAi,
        };
    }
    if let Some(explicit) = style {
        return explicit;
    }
    match provider_id {
        AiProviderId::Anthropic => ProviderStyle::Anthropic,
        AiProviderId::Google => ProviderStyle::Google,
        _ => ProviderStyle::OpenAi,
    }
}

pub fn resolve_openai_api(
    provider_id: AiProviderId,
    openai_api: Option<OpenAiApiFormat>,
    model_id: Option<&str>,
) -> OpenAiApiFormat {
    if let Some(fixed) = resolve_provider_model_protocol(provider_id, model_id) {
        return match fixed {
            FixedModelProtocol::Responses => OpenAiApiFormat::Responses,
            _ => OpenAiApiFormat::Chat,
        };
    }
    match openai_api {
        Some(OpenAiApiFormat::Responses) => OpenAiApiFormat::Responses,
        _ => OpenAiApiFormat::Chat,
    }
}

/// Port of `infrastructure/ai/ollamaCompatBaseUrl.ts:normalizeOllamaSdkBaseURL`.
pub fn normalize_ollama_sdk_base_url(base_url: &str) -> String {
    let trimmed = base_url.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if lower == "https://ollama.com" || lower == "http://ollama.com" {
        return format!("{trimmed}/v1");
    }
    if lower == "https://ollama.com/api" || lower == "http://ollama.com/api" {
        let prefix = &trimmed[..trimmed.len() - 4];
        return format!("{prefix}/v1");
    }
    if trimmed.is_empty() {
        base_url.to_string()
    } else {
        trimmed.to_string()
    }
}

/// Port of `infrastructure/ai/opencodeGo.ts:withOpencodeGoAutoConfiguredModel`.
pub fn with_opencode_go_auto_configured_model(
    existing: &ProviderConfig,
    updated: &mut ProviderConfig,
) {
    if existing.provider_id != AiProviderId::OpencodeGo {
        return;
    }
    let has_existing_model = existing
        .default_model
        .as_deref()
        .is_some_and(|m| !m.trim().is_empty());
    let has_updated_model = updated
        .default_model
        .as_deref()
        .is_some_and(|m| !m.trim().is_empty());
    if has_existing_model || has_updated_model {
        return;
    }
    if updated
        .api_key
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty())
    {
        updated.default_model = Some(OPENCODE_GO_DEFAULT_MODEL.to_string());
    }
}

/// Port of `infrastructure/ai/opencodeGo.ts:shouldAutoActivateOpencodeGo`.
pub fn should_auto_activate_opencode_go(
    existing: &ProviderConfig,
    other_providers_enabled: bool,
    api_key_present: bool,
) -> bool {
    if existing.provider_id != AiProviderId::OpencodeGo {
        return false;
    }
    if existing.enabled || other_providers_enabled {
        return false;
    }
    if existing
        .api_key
        .as_deref()
        .is_some_and(|k| !k.trim().is_empty())
    {
        return false;
    }
    api_key_present
}

/// Port of `SettingsAITab.tsx:1094-1120` mutually-exclusive provider activation.
pub fn toggle_provider_enabled_mutually_exclusive(
    providers: &mut [ProviderConfig],
    active_provider_id: &mut String,
    active_model_id: &mut String,
    target_id: &str,
    enabled: bool,
) {
    if enabled {
        let target_default_model = providers
            .iter()
            .find(|p| p.id == target_id)
            .and_then(|p| p.default_model.clone());
        *active_provider_id = target_id.to_string();
        if let Some(model) = target_default_model.filter(|m| !m.is_empty()) {
            *active_model_id = model;
        }
        for p in providers.iter_mut() {
            if p.id == target_id {
                p.enabled = true;
            } else if p.enabled {
                p.enabled = false;
            }
        }
    } else {
        if active_provider_id == target_id {
            active_provider_id.clear();
            active_model_id.clear();
        }
        if let Some(p) = providers.iter_mut().find(|p| p.id == target_id) {
            p.enabled = false;
        }
    }
}

// ============================================================================
// Model Metadata, Suggestions & Discovery (`modelMetadata.ts`, `ModelSelector.tsx`,
// `modelDiscoveryHeaders.ts`, `providerConnectionProbe.ts`)
// ============================================================================
