//! Search the configured provider and normalize results for Catty.
use crate::types::TransportError;
use reqwest::{Client, Url};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    #[default]
    Tavily,
    Exa,
    Bocha,
    DeepSeek,
    Zhipu,
    Searxng,
}

impl Provider {
    pub const ALL: [Self; 6] = [
        Self::Tavily,
        Self::Exa,
        Self::Bocha,
        Self::DeepSeek,
        Self::Zhipu,
        Self::Searxng,
    ];
    pub fn id(self) -> &'static str {
        match self {
            Self::Tavily => "tavily",
            Self::Exa => "exa",
            Self::Bocha => "bocha",
            Self::DeepSeek => "deepseek",
            Self::Zhipu => "zhipu",
            Self::Searxng => "searxng",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Tavily => "Tavily",
            Self::Exa => "Exa",
            Self::Bocha => "Bocha",
            Self::DeepSeek => "DeepSeek",
            Self::Zhipu => "Zhipu",
            Self::Searxng => "SearXNG",
        }
    }
    pub fn endpoint(self) -> &'static str {
        match self {
            Self::Tavily => "https://api.tavily.com",
            Self::Exa => "https://api.exa.ai",
            Self::Bocha => "https://api.bochaai.com",
            Self::DeepSeek => "https://api.deepseek.com",
            Self::Zhipu => "https://open.bigmodel.cn/api/paas/v4",
            Self::Searxng => "",
        }
    }
    pub fn requires_key(self) -> bool {
        self != Self::Searxng
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|p| p.id().eq_ignore_ascii_case(id))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Config {
    pub provider_id: Provider,
    pub enabled: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_host: String,
    pub max_results: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credential_slot: Option<uuid::Uuid>,
    #[serde(default, rename = "apiKey", skip_serializing_if = "Option::is_none")]
    pub sealed_api_key: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            provider_id: Provider::Tavily,
            enabled: false,
            api_host: String::new(),
            max_results: 5,
            credential_slot: None,
            sealed_api_key: None,
        }
    }
}

impl Config {
    pub fn endpoint(&self) -> &str {
        if self.api_host.is_empty() {
            self.provider_id.endpoint()
        } else {
            &self.api_host
        }
    }
    pub fn ready(&self) -> bool {
        self.enabled
            && (!self.provider_id.requires_key()
                || self.credential_slot.is_some()
                || self
                    .sealed_api_key
                    .as_deref()
                    .is_some_and(|s| !s.is_empty()))
            && Url::parse(self.endpoint())
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
    }
}

#[derive(Serialize, PartialEq, Debug)]
pub struct Hit {
    pub title: String,
    pub url: String,
    pub content: String,
}

pub async fn search(
    config: &Config,
    key: Option<&str>,
    query: &str,
    max_results: Option<i64>,
) -> Result<Vec<Hit>, TransportError> {
    use Provider::*;
    if !config.ready() || (config.provider_id.requires_key() && key.is_none_or(str::is_empty)) {
        return Err(TransportError::Protocol(
            "Web search is not configured".into(),
        ));
    }
    if query.is_empty() {
        return Err(TransportError::Protocol("Missing search query".into()));
    }
    let max = max_results
        .unwrap_or(i64::from(config.max_results))
        .clamp(1, 20);
    let host = config.endpoint().trim_end_matches('/');
    let client = crate::http_proxy::apply_http_network_proxy(
        Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none()),
    )?
    .build()
    .map_err(|e| TransportError::Connect(e.to_string()))?;
    let query = query.to_string();
    let provider = config.provider_id;
    let request = match provider {
        Searxng => client
            .get(format!("{host}/search"))
            .query(&[("q", query.as_str()), ("format", "json")]),
        DeepSeek => {
            let query = query.trim();
            if query.is_empty() || query.chars().count() > 128 {
                return Err(TransportError::Protocol(
                    "DeepSeek search queries must contain 1 to 128 Unicode characters.".into(),
                ));
            }
            let base = if host.ends_with("/v1") {
                host.to_owned()
            } else {
                format!("{host}/v1")
            };
            client
                .post(format!("{base}/tools/search"))
                .bearer_auth(key.unwrap_or_default())
                .json(&json!({"query":query,"count":max}))
        }
        Tavily => client
            .post(format!("{host}/search"))
            .bearer_auth(key.unwrap_or_default())
            .json(&json!({"query":query,"max_results":max,"search_depth":"basic"})),
        Exa => client
            .post(format!("{host}/search"))
            .header("x-api-key", key.unwrap_or_default())
            .json(&json!({"query":query,"numResults":max,"contents":{"text":true}})),
        Bocha => client
            .post(format!("{host}/v1/web-search"))
            .bearer_auth(key.unwrap_or_default())
            .json(&json!({"query":query,"count":max,"summary":true})),
        Zhipu => client
            .post(format!("{host}/web_search"))
            .bearer_auth(key.unwrap_or_default())
            .json(&json!({"search_query":query,"search_engine":"search_std"})),
    };
    let response = request
        .send()
        .await
        .map_err(|e| TransportError::Connect(e.without_url().to_string()))?;
    if !response.status().is_success() {
        return Err(TransportError::Protocol(format!(
            "Search provider returned HTTP {}",
            response.status().as_u16()
        )));
    }
    let data: Value = response
        .json()
        .await
        .map_err(|_| TransportError::Protocol("Search provider returned invalid JSON".into()))?;
    let rows = match provider {
        Bocha => data.pointer("/webPages/value"),
        Zhipu => data.get("search_result"),
        _ => data.get("results"),
    };
    if provider == DeepSeek && rows.is_none_or(|v| !v.is_array()) {
        return Err(TransportError::Protocol(
            "Search provider returned invalid results".into(),
        ));
    }
    let mut hits = vec![];
    for row in rows
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(max as usize)
    {
        let get = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
        let content = match provider {
            Exa => get("text"),
            Bocha | DeepSeek => {
                let summary = get("summary");
                if summary.is_empty() {
                    get("snippet")
                } else {
                    summary
                }
            }
            _ => get("content"),
        };
        hits.push(Hit {
            title: get(if provider == Bocha { "name" } else { "title" }).into(),
            url: get(if provider == Zhipu { "link" } else { "url" }).into(),
            content: content.into(),
        });
    }
    Ok(hits)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    #[tokio::test]
    async fn all_six_providers_send_the_original_requests_and_normalize_their_results() {
        for provider in Provider::ALL {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let host = format!("http://{}", listener.local_addr().unwrap());
            let fixture = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = vec![];
                let mut block = [0u8; 512];
                let (head, body) = loop {
                    let n = stream.read(&mut block).await.unwrap();
                    assert!(n > 0);
                    bytes.extend_from_slice(&block[..n]);
                    if let Some(i) = bytes.windows(4).position(|p| p == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&bytes[..i]).to_string();
                        let len = head
                            .lines()
                            .filter_map(|l| l.split_once(':'))
                            .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                            .map_or(0, |(_, v)| v.trim().parse().unwrap());
                        if bytes.len() >= i + 4 + len {
                            break (
                                head,
                                serde_json::from_slice::<Value>(&bytes[i + 4..i + 4 + len])
                                    .unwrap_or_default(),
                            );
                        }
                    }
                };
                let head = head.to_ascii_lowercase();
                if provider.requires_key() {
                    assert!(head.contains(if provider == Provider::Exa {
                        "x-api-key: fixture"
                    } else {
                        "authorization: bearer fixture"
                    }));
                } else {
                    assert!(!head.contains("authorization:"));
                }
                let rows = [
                    json!({"name":"one","title":"one","url":"https://example.org","link":"https://example.org","text":"ok","content":"ok","snippet":"fallback","summary":"ok"}),
                    json!({}),
                ];
                let (prefix, response) = match provider {
                    Provider::Searxng => ("get /search?q=", json!({"results":rows})),
                    Provider::Tavily => {
                        assert_eq!(
                            body,
                            json!({"query":"中文 + test","max_results":1,"search_depth":"basic"})
                        );
                        ("post /search ", json!({"results":rows}))
                    }
                    Provider::Exa => {
                        assert_eq!(
                            body,
                            json!({"query":"中文 + test","numResults":1,"contents":{"text":true}})
                        );
                        ("post /search ", json!({"results":rows}))
                    }
                    Provider::Bocha => {
                        assert_eq!(
                            body,
                            json!({"query":"中文 + test","count":1,"summary":true})
                        );
                        ("post /v1/web-search ", json!({"webPages":{"value":rows}}))
                    }
                    Provider::DeepSeek => {
                        assert_eq!(body, json!({"query":"中文 + test","count":1}));
                        ("post /v1/tools/search ", json!({"results":rows}))
                    }
                    Provider::Zhipu => {
                        assert_eq!(
                            body,
                            json!({"search_query":"中文 + test","search_engine":"search_std"})
                        );
                        ("post /web_search ", json!({"search_result":rows}))
                    }
                };
                assert!(head.starts_with(prefix), "{head}");
                if provider == Provider::Searxng {
                    assert!(head.contains("%2b"));
                    assert!(head.contains("format=json"));
                }
                let raw = response.to_string();
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{raw}",raw.len()).as_bytes()).await.unwrap();
            });
            let config = Config {
                provider_id: provider,
                enabled: true,
                api_host: if provider == Provider::DeepSeek {
                    format!("{host}/v1/")
                } else {
                    host
                },
                max_results: 5,
                credential_slot: provider.requires_key().then(uuid::Uuid::new_v4),
                ..Default::default()
            };
            let result = search(&config, Some("fixture"), "中文 + test", Some(1))
                .await
                .unwrap();
            fixture.await.unwrap();
            assert_eq!(
                result,
                vec![Hit {
                    title: "one".into(),
                    url: "https://example.org".into(),
                    content: "ok".into()
                }]
            );
            if provider == Provider::DeepSeek {
                assert!(
                    search(&config, Some("fixture"), &"猫".repeat(129), None)
                        .await
                        .is_err()
                );
            }
        }
    }
}
