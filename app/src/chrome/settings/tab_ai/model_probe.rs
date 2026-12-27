use super::model_probe_result::{
    catalog_match, has_embedded_error, model_result, unsupported_tokens,
};
use super::model_probe_target::model_probe_target;
use super::*;
use netcatty_transport::http_proxy::HttpNetworkProxyConfig;

pub(super) struct ProviderProbe {
    pub id: AiProviderId,
    pub base: String,
    pub endpoint: String,
    pub style: ProviderStyle,
    pub format: OpenAiApiFormat,
    pub model: String,
    pub key: String,
    pub headers: BTreeMap<String, String>,
    pub skip_tls: bool,
}

impl ProviderProbe {
    pub(super) async fn run(self, proxy: &HttpNetworkProxyConfig) -> ProviderProbeClassification {
        let start = Instant::now();
        let elapsed = || start.elapsed().as_millis() as u64;
        let model = self.model.trim();
        let key = self.key.trim();
        let headers = build_model_discovery_headers(
            self.style,
            (!key.is_empty()).then_some(key),
            &self.headers,
            Some(&self.base),
        );
        let url = build_provider_probe_url(&self.base, &self.endpoint);
        let mut first = discovery::get_with_proxy(url, headers, self.skip_tls, proxy).await;
        if model.is_empty() {
            return classify_provider_probe_response(
                first.ok,
                first.status,
                elapsed(),
                Some(&first.data),
                first.error.as_deref(),
                None,
            );
        }
        // Never submit a generation request on auth, transport or rate-limit errors.
        let count = if first.ok {
            let (found, count) = catalog_match(&first.data, model, self.style);
            if found {
                let latency_ms = elapsed();
                return ProviderProbeClassification {
                    health: if latency_ms >= 3000 {
                        ProviderProbeHealth::Warn
                    } else {
                        ProviderProbeHealth::Ok
                    },
                    latency_ms,
                    status_code: first.status,
                    model_count: count,
                    error: None,
                };
            }
            count
        } else if matches!(first.status, 404 | 405 | 501) {
            None
        } else {
            remove_generic_http_error(&mut first);
            return model_result(&first, elapsed(), None);
        };

        // A missing catalog entry may be a private model or an alias.
        let mut id = self.id;
        let mut retry = false;
        loop {
            let (url, headers, body) = model_probe_target(
                id,
                self.style,
                self.format,
                &self.base,
                model,
                key,
                &self.headers,
                retry,
            );
            let chat = url.ends_with("/chat/completions");
            let mut response = discovery::request_with_proxy(
                url,
                headers,
                (!body.is_null()).then_some(body),
                self.skip_tls,
                proxy,
            )
            .await;
            remove_generic_http_error(&mut response);
            if id == AiProviderId::Ollama
                && self.style == ProviderStyle::OpenAi
                && matches!(response.status, 404 | 405)
                && !has_embedded_error(&response.data)
            {
                id = AiProviderId::OpenAi;
                continue;
            }
            if chat
                && !retry
                && !response.ok
                && response.status == 400
                && unsupported_tokens(&response)
            {
                retry = true;
                continue;
            }
            return model_result(&response, elapsed(), count);
        }
    }
}

// The HTTP client supplies status text even when the server has a more specific JSON error.
fn remove_generic_http_error(response: &mut HttpGetResponse) {
    if response
        .error
        .as_ref()
        .is_some_and(|s| s == &format!("HTTP {}", response.status))
    {
        response.error = None;
    }
}

#[cfg(test)]
#[path = "model_probe_tests.rs"]
mod tests;
