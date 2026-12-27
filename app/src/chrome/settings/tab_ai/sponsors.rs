//! The public directory supplies presets only. Never refresh credentials or
//! re-point an existing configuration when its directory entry changes.
use super::*;
use netcatty_ui::i18n::Messages;
use serde::Deserialize;
use std::sync::{Arc, LazyLock, RwLock};

const MAX_BYTES: usize = 384 * 1024;
#[cfg(test)]
const OFFLINE: &[u8] = include_bytes!("../../../../../packages/sponsors/initial.json");
type Rows = Vec<Arc<Sponsor>>;
static CURRENT: LazyLock<RwLock<Rows>> = LazyLock::new(|| {
    // Never resurrect a paid listing from an undated build-time snapshot.
    #[cfg(not(test))]
    let rows = Vec::new();
    #[cfg(test)]
    let rows = validate(serde_json::from_slice(OFFLINE).unwrap()).unwrap();
    RwLock::new(rows)
});

#[derive(Deserialize, Debug)]
pub(super) struct CopyText {
    pub name: String,
    pub badge: String,
    pub tagline: String,
    pub description: String,
    pub cta: String,
}

#[derive(Deserialize, Debug)]
pub(super) struct Sponsor {
    pub id: String,
    enabled: bool,
    #[serde(rename = "expiresAt")]
    expires_at: Option<i64>,
    #[serde(rename = "baseURL")]
    base_url: String,
    pub url: String,
    style: String,
    format: String,
    #[serde(rename = "contextWindow")]
    context_window: Option<u64>,
    pub models: Vec<String>,
    pub icon: String,
    aliases: Vec<String>,
    copy: BTreeMap<String, CopyText>,
}

impl Sponsor {
    pub fn active_at(&self, now: i64) -> bool {
        self.expires_at.is_none_or(|end| now < end)
    }

    pub fn localized(&self, messages: Messages) -> &CopyText {
        self.copy.get(messages.locale()).unwrap_or(&self.copy["en"])
    }

    pub fn matches(&self, terms: &[&str], messages: Messages) -> bool {
        if terms.is_empty() {
            return true;
        }
        let c = self.localized(messages);
        let mut parts = vec![
            self.id.as_str(),
            &self.base_url,
            &c.name,
            &c.tagline,
            &c.badge,
            &c.description,
            &self.copy["en"].name,
            ProviderPickerTab::Sponsor.label(messages),
        ];
        parts.extend(self.aliases.iter().chain(&self.models).map(String::as_str));
        let haystack = parts.join(" ").to_lowercase();
        terms.iter().all(|term| haystack.contains(term))
    }

    pub fn apply(&self, p: &mut ProviderConfig, messages: Messages) {
        p.sponsor_id = Some(self.id.clone());
        p.name = self.localized(messages).name.clone();
        p.base_url = Some(self.base_url.clone());
        p.style = ProviderStyle::from_wire(&self.style);
        p.openai_api = (self.style == "openai" && self.format == "responses")
            .then_some(OpenAiApiFormat::Responses);
        p.default_model = self.models.first().cloned();
        p.context_window = self.context_window;
        p.icon_data_url = (!self.icon.is_empty()).then(|| self.icon.clone());
    }
}

pub(super) fn all() -> Rows {
    let now = chrono::Utc::now().timestamp();
    CURRENT
        .read()
        .unwrap()
        .iter()
        .filter(|s| s.active_at(now))
        .cloned()
        .collect()
}
pub(super) fn get(id: &str) -> Option<Arc<Sponsor>> {
    CURRENT
        .read()
        .unwrap()
        .iter()
        .find(|s| s.id == id && s.active_at(chrono::Utc::now().timestamp()))
        .cloned()
}

pub(super) fn models(pid: AiProviderId, key: Option<&str>) -> Vec<String> {
    if let Some(s) = get(key.unwrap_or(pid.as_str())) {
        return s.models.clone();
    }
    if key.is_some()
        || matches!(
            pid,
            AiProviderId::Hualong | AiProviderId::Marucode | AiProviderId::Zhenapi
        )
    {
        return vec![];
    }
    provider_preset(pid)
        .default_models
        .iter()
        .map(|s| s.to_string())
        .collect()
}

fn valid_url(s: &str, api: bool) -> bool {
    let Ok(url) = reqwest::Url::parse(s) else {
        return false;
    };
    s.len() <= 512
        && s.starts_with("https://")
        && !s.contains(['"', '\\'])
        && !s.contains(char::is_control)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
        && (!api || url.query().is_none())
        && url.domain().is_some_and(|host| {
            host.rsplit_once('.').is_some_and(|(_, tld)| {
                tld.len() >= 2
                    && tld.bytes().all(|c| c.is_ascii_alphabetic())
                    && !matches!(tld, "local" | "localhost" | "internal")
            })
        })
}

fn valid_icon(s: &str) -> bool {
    use base64::Engine;
    if s.is_empty() {
        return true;
    }
    if s.len() > 32768 {
        return false;
    }
    let Some(data) = s.strip_prefix("data:image/png;base64,") else {
        return false;
    };
    let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return false;
    };
    bytes.len() >= 24
        && bytes.starts_with(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR")
        && bytes[16..24]
            .chunks_exact(4)
            .all(|v| (1..=256).contains(&u32::from_be_bytes(v.try_into().unwrap())))
}

fn validate(rows: Vec<Sponsor>) -> Option<Rows> {
    let mut ids = HashSet::new();
    if rows.len() > 48 {
        return None;
    }
    for s in &rows {
        if !s.enabled
            || !ids.insert(&s.id)
            || s.id.len() > 40
            || !s.id.as_bytes().first()?.is_ascii_lowercase()
            || !s
                .id
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || s.id == "custom"
            || !matches!(
                AiProviderId::from_wire(&s.id),
                AiProviderId::Custom
                    | AiProviderId::Hualong
                    | AiProviderId::Marucode
                    | AiProviderId::Zhenapi
            )
            || !valid_url(&s.base_url, true)
            || !valid_url(&s.url, false)
            || ProviderStyle::from_wire(&s.style).is_none()
            || !matches!(s.format.as_str(), "chat" | "responses")
            || s.context_window
                .is_some_and(|v| !(1024..=10_000_000).contains(&v))
            || !valid_icon(&s.icon)
            || s.aliases.len() > 40
            || s.models.is_empty()
            || s.models.len() > 100
            || s.models.iter().any(|m| {
                m.is_empty()
                    || m.len() > 128
                    || m.contains("..")
                    || !m
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || b"_:.+/-".contains(&c))
            })
            || !s.copy.contains_key("en")
            || s.copy.len() > 6
            || s.copy.values().any(|c| {
                c.name.trim().is_empty()
                    || c.cta.trim().is_empty()
                    || [&c.name, &c.badge, &c.tagline, &c.description, &c.cta]
                        .iter()
                        .any(|v| v.len() > 4800 || v.contains(char::is_control))
            })
        {
            return None;
        }
    }
    Some(rows.into_iter().map(Arc::new).collect())
}

#[derive(Deserialize)]
struct Directory {
    schema: u32,
    version: u64,
    providers: Vec<Sponsor>,
    #[serde(rename = "refreshAt")]
    refresh_at: Option<i64>,
}
fn parse_directory(bytes: &[u8]) -> Option<(Rows, Option<i64>)> {
    if bytes.len() > MAX_BYTES {
        return None;
    }
    let d: Directory = serde_json::from_slice(bytes).ok()?;
    if d.schema != 1 || d.version == 0 {
        return None;
    }
    Some((validate(d.providers)?, d.refresh_at))
}

#[cfg(test)]
fn parse(bytes: &[u8]) -> Option<Rows> {
    parse_directory(bytes).map(|(rows, _)| rows)
}

fn refresh_delay(max: Duration, boundary: Option<i64>, now: i64) -> Duration {
    boundary.map_or(max, |at| {
        max.min(Duration::from_secs(at.saturating_sub(now).max(0) as u64))
    })
}

#[cfg(not(test))]
async fn download() -> Option<Vec<u8>> {
    use netcatty_transport::http_proxy::{apply_http_network_proxy_config, global_http_proxy};
    netcatty_transport::init_tls_crypto_provider();
    let builder = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .redirect(reqwest::redirect::Policy::none());
    let client = apply_http_network_proxy_config(builder, &global_http_proxy())
        .ok()?
        .build()
        .ok()?;
    let mut res = client
        .get("https://sponsors.netcatty.app/v1/providers")
        .send()
        .await
        .ok()?;
    if !res.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = res.chunk().await.ok()? {
        if bytes.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some(bytes)
}

#[cfg(not(test))]
fn cached(path: &std::path::Path) -> Option<(Rows, Duration)> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_BYTES as u64 {
        return None;
    }
    let (rows, boundary) = parse_directory(&std::fs::read(path).ok()?)?;
    let delay = meta
        .modified()
        .ok()
        .and_then(|m| m.elapsed().ok())
        .and_then(|age| Duration::from_secs(86400).checked_sub(age))
        .unwrap_or_default();
    Some((
        rows,
        refresh_delay(delay, boundary, chrono::Utc::now().timestamp()),
    ))
}

#[cfg(not(test))]
pub(crate) fn start(root: &std::path::Path, cx: &mut App) {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let path = root.join("sponsor-catalog-v1.json");
        use futures::StreamExt;
        let (changed, mut updates) = futures::channel::mpsc::unbounded::<()>();
        cx.spawn(async move |cx| {
            while updates.next().await.is_some() {
                let _ = cx.update(|cx| cx.refresh_windows());
            }
        })
        .detach();
        TokioRuntime::spawn(cx, async move {
            if let Some((rows, delay)) = cached(&path) {
                *CURRENT.write().unwrap() = rows;
                let _ = changed.unbounded_send(());
                tokio::time::sleep(delay).await;
            }
            loop {
                // Repaint at a local expiry even when the request fails.
                let _ = changed.unbounded_send(());
                let mut delay = Duration::from_secs(86400);
                if let Some(bytes) = download().await {
                    if let Some((rows, boundary)) = parse_directory(&bytes) {
                        delay = refresh_delay(delay, boundary, chrono::Utc::now().timestamp())
                            .max(Duration::from_secs(30));

                        *CURRENT.write().unwrap() = rows;
                        let _ = changed.unbounded_send(());
                        let _ = crate::runtime::settings_runtime::write_atomic(&path, &bytes);
                    }
                }
                tokio::time::sleep(delay).await;
            }
        })
        .detach();
    });
}

#[cfg(test)]
mod tests {
    use super::{parse, AiProviderId, Messages, OpenAiApiFormat, ProviderConfig, OFFLINE};
    use serde_json::{json, Value};

    fn fixture() -> Value {
        json!({"schema":1,"version":1,"providers":serde_json::from_slice::<Value>(OFFLINE).unwrap()})
    }

    #[test]
    fn timed_listing_expires_even_offline() {
        let mut d = fixture();
        d["providers"][0]["expiresAt"] = json!(125);
        d["refreshAt"] = json!(125);
        let (rows, boundary) = super::parse_directory(&serde_json::to_vec(&d).unwrap()).unwrap();
        assert!(rows[0].active_at(124));
        assert!(!rows[0].active_at(125));
        assert!(rows[1].active_at(126));
        let day = std::time::Duration::from_secs(86400);
        assert_eq!(super::refresh_delay(day, boundary, 100).as_secs(), 25);
        assert_eq!(super::refresh_delay(day, boundary, 130).as_secs(), 0);
        assert_eq!(super::refresh_delay(day, None, 100), day);
    }

    #[test]
    fn offline_and_cloud_defaults_match() {
        let rows = parse(&serde_json::to_vec(&fixture()).unwrap()).unwrap();
        let s = rows.iter().find(|s| s.id == "marucode").unwrap();
        let mut p = ProviderConfig::from_preset("a".into(), AiProviderId::Marucode);
        s.apply(&mut p, Messages::for_locale("zh-CN"));
        assert_eq!(p.openai_api, Some(OpenAiApiFormat::Responses));
        assert_eq!(p.context_window, Some(256000));
        assert_eq!(p.default_model.as_deref(), Some("gpt-6.3-astra"));
        assert_eq!(&p.model_defaults()[..2], &["gpt-6.3-astra", "gpt-6.2-sol"]);
        assert!(p.api_key.is_none() && !p.enabled);
    }

    #[test]
    fn custom_sponsor_roundtrip_and_removal_preserve_user_settings() {
        let mut d = fixture();
        d["providers"][0]["id"] = json!("new-partner");
        let rows = parse(&serde_json::to_vec(&d).unwrap()).unwrap();
        let mut p = ProviderConfig::from_preset("new".into(), AiProviderId::Custom);
        rows[0].apply(&mut p, Messages::for_locale("en"));
        p.api_key = Some("encrypted-placeholder".into());
        p.base_url = Some("https://chosen.example.org/v1".into());
        let copy = ProviderConfig::from_json(&p.to_json()).unwrap();
        assert_eq!(copy.sponsor_key(), "new-partner");
        assert!(copy.model_defaults().is_empty());
        assert_eq!(copy.base_url, p.base_url);
        assert_eq!(copy.api_key, p.api_key);
        assert_eq!(copy.default_model, p.default_model);
        assert_eq!(copy.style, p.style);
    }

    #[test]
    fn invalid_refresh_is_rejected_but_empty_catalog_is_valid() {
        let mut d = fixture();
        for (k, v) in [
            ("id", json!("custom")),
            ("id", json!("openai")),
            ("id", json!("marucode")),
            ("baseURL", json!("https://127.0.0.1/v1")),
            ("url", json!("file:///foo")),
            ("icon", json!("data:image/svg+xml,x")),
            ("models", json!(["../bad"])),
            ("enabled", json!(false)),
        ] {
            let mut invalid = d.clone();
            invalid["providers"][0][k] = v;
            assert!(
                parse(&serde_json::to_vec(&invalid).unwrap()).is_none(),
                "{k}"
            );
        }
        d["providers"] = json!([]);
        assert!(parse(&serde_json::to_vec(&d).unwrap()).unwrap().is_empty());
        d["schema"] = json!(2);
        assert!(parse(&serde_json::to_vec(&d).unwrap()).is_none());
    }
}
