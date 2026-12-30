//! Host-owned HTTP requests for network-authorized plugins. Resolve and pin
//! the permitted endpoint before redeeming a single-use credential.
use crate::plugin_host::{package::validator, CredentialLeases};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, SET_COOKIE};
use std::sync::LazyLock;
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::time::Duration;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value as Json};
use tokio_util::sync::CancellationToken;

use super::endpoint::{
    internal_control_ports, is_loopback_ip, is_unconditionally_blocked_ip, normalize_ip,
    resolve_and_validate_dns, StreamEndpoint, StreamTransport,
};

const MAX_REQUEST_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_RESPONSE_BODY_BYTES: usize = 8 * 1024 * 1024;

const MAX_HEADERS: usize = 64;
const MAX_HEADER_BYTES: usize = 64 * 1024;
static LEASE: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("SecretLeaseRef"));
static AUTH: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("PluginNetworkAuthorization"));

pub async fn execute_http_request(
    params: &Json,
    allow_local: bool,
    cancel: CancellationToken,
) -> Result<Json, &'static str> {
    execute_http_request_with_leases(params, allow_local, cancel, None).await
}

pub async fn execute_http_request_with_leases(
    params: &Json,
    allow_local: bool,
    cancel: CancellationToken,
    leases: Option<&CredentialLeases>,
) -> Result<Json, &'static str> {
    let raw_url = params["url"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 8192)
        .ok_or("Invalid HTTP request URL")?;
    let parsed = url::Url::parse(raw_url).map_err(|_| "Invalid HTTP request URL")?;
    let scheme = parsed.scheme();
    if scheme != "http" && scheme != "https" {
        return Err("Only http and https URLs are supported");
    }
    // reqwest can synthesize Basic auth from userinfo. Never allow URL
    // credentials to compete with the host's authorization header.
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || raw_url
            .split_once("://")
            .and_then(|(_, tail)| tail.split(['/', '?', '#']).next())
            .is_some_and(|authority| authority.contains('@'))
    {
        return Err("HTTP URL credentials are not allowed");
    }
    let host = parsed.host_str().ok_or("Invalid HTTP request URL")?;
    let port = parsed
        .port_or_known_default()
        .ok_or("Invalid HTTP request URL")?;

    let target = StreamEndpoint {
        endpoint: format!(
            "{}://{host}:{port}",
            if scheme == "https" { "tls" } else { "tcp" }
        ),
        transport: if scheme == "https" {
            StreamTransport::Tls
        } else {
            StreamTransport::Tcp
        },
        host: host.trim_matches(['[', ']']).to_ascii_lowercase(),
        port,
    };
    let method_str = match params.get("method") {
        None | Some(Json::Null) => "GET",
        Some(v) => v.as_str().ok_or("Unsupported HTTP method")?,
    };
    let method = match method_str {
        "GET" => reqwest::Method::GET,
        "POST" => reqwest::Method::POST,
        "PUT" => reqwest::Method::PUT,
        "DELETE" => reqwest::Method::DELETE,
        "PATCH" => reqwest::Method::PATCH,
        "HEAD" => reqwest::Method::HEAD,
        _ => return Err("Unsupported HTTP method"),
    };
    let timeout_ms = match params.get("timeoutMs") {
        None | Some(Json::Null) => 30_000,
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=300_000).contains(n))
            .ok_or("Invalid HTTP timeout")?,
    };
    let mut headers = request_headers(params.get("headers"))?;
    let body = params.get("body").map(decode_body).transpose()?;
    if body.is_some() && matches!(method_str, "GET" | "HEAD") {
        return Err("HTTP GET and HEAD requests do not allow bodies");
    }
    if params
        .get("authorization")
        .is_some_and(|v| !AUTH.is_valid(v))
    {
        return Err("Invalid network authorization");
    }
    let lease = params.get("credentialLease");
    if let Some(reference) = lease {
        if leases.is_none() || !LEASE.is_valid(reference) {
            return Err("Invalid network credential lease");
        }
        if headers.len() == MAX_HEADERS && !headers.contains_key(AUTHORIZATION) {
            return Err("Too many HTTP headers");
        }
    }
    if cancel.is_cancelled() {
        return Err("HTTP request cancelled");
    }

    let pinned_addr = resolve_and_validate_dns(&target, allow_local, &cancel).await?;
    let blocked_ports = internal_control_ports();
    let norm_ip = normalize_ip(pinned_addr.ip());
    if is_unconditionally_blocked_ip(norm_ip)
        || (is_loopback_ip(norm_ip) && blocked_ports.contains(&port))
    {
        return Err("HTTP requests cannot reach blocked or control endpoints");
    }

    // The plugin may issue the process's first request, before SSH or
    // any other network client has initialized the shared TLS provider.
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        crate::init_tls_crypto_provider();
    }
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_millis(timeout_ms))
        .resolve(host, pinned_addr)
        .build()
        .map_err(|_| "HTTP client unavailable")?;

    if cancel.is_cancelled() {
        return Err("HTTP request cancelled");
    }
    if let (Some(reference), Some(leases)) = (lease, leases) {
        let operation = network_operation(&parsed);
        let secret = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("HTTP request cancelled"),
            result = leases.consume(reference, &operation) => result.map_err(|_| "Network credential unavailable")?,
        };
        let authorization = credential_header(&params["authorization"], secret)?;
        headers.insert(AUTHORIZATION, authorization);
        if headers
            .iter()
            .map(|(k, v)| k.as_str().len() + v.as_bytes().len())
            .sum::<usize>()
            > MAX_HEADER_BYTES
        {
            return Err("HTTP headers exceed size limit");
        }
    }
    let mut req = client.request(method, parsed).headers(headers);
    if let Some(bytes) = body {
        req = req.body(bytes);
    }
    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err("HTTP request cancelled"),
        res = req.send() => res.map_err(|_| "HTTP request failed")?,
    };

    let status = response.status().as_u16();
    let mut resp_headers = HashMap::new();
    let mut header_bytes = 0;
    let mut header_count = 0;
    for (name, value) in response.headers() {
        if name == SET_COOKIE {
            continue;
        }
        header_count += 1;
        header_bytes += name.as_str().len() + value.as_bytes().len();
        if header_count > MAX_HEADERS || header_bytes > MAX_HEADER_BYTES {
            return Err("HTTP response headers exceed limit");
        }
        if let Ok(text) = value.to_str() {
            resp_headers.insert(name.as_str().to_ascii_lowercase(), text.to_owned());
        }
    }

    let mut body_bytes = Vec::new();
    let mut stream = response;
    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err("HTTP request cancelled"),
            chunk = stream.chunk() => chunk.map_err(|_| "HTTP response read failed")?,
        };
        let Some(chunk) = next else {
            break;
        };
        if body_bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BODY_BYTES {
            return Err("HTTP response exceeds size limit");
        }
        body_bytes.extend_from_slice(&chunk);
    }

    Ok(json!({
        "status": status,
        "headers": resp_headers,
        "body": {
            "encoding": "base64",
            "data": STANDARD.encode(&body_bytes),
        }
    }))
}

fn network_operation(url: &url::Url) -> String {
    // Same canonical form as Electron's URL.origin, without a default port,
    // userinfo, path or query. Never trust an operation supplied by the guest.
    format!("network:{}", url.origin().ascii_serialization())
}

fn credential_header(auth: &Json, secret: Zeroizing<String>) -> Result<HeaderValue, &'static str> {
    if secret.is_empty() {
        return Err("Empty HTTP credential");
    }
    let value = if auth["scheme"] == "Basic" {
        let user = auth["username"].as_str().unwrap_or_default();
        let plain = Zeroizing::new(format!("{user}:{}", secret.as_str()));
        let mut header = Zeroizing::new(String::with_capacity(6 + plain.len().div_ceil(3) * 4));
        header.push_str("Basic ");
        STANDARD.encode_string(plain.as_bytes(), &mut header);
        header
    } else {
        Zeroizing::new(format!("Bearer {}", secret.as_str()))
    };
    if value.len() > 8192 {
        return Err("HTTP authorization exceeds limit");
    }
    let mut header =
        HeaderValue::from_bytes(value.as_bytes()).map_err(|_| "Invalid HTTP credential")?;
    header.set_sensitive(true);
    Ok(header)
}

fn request_headers(raw: Option<&Json>) -> Result<HeaderMap, &'static str> {
    let mut headers = HeaderMap::new();
    let Some(raw) = raw else { return Ok(headers) };
    let fields = raw.as_object().ok_or("Invalid HTTP headers")?;
    if fields.len() > MAX_HEADERS {
        return Err("Too many HTTP headers");
    }
    let mut bytes = 0;
    for (key, value) in fields {
        let name =
            HeaderName::from_bytes(key.as_bytes()).map_err(|_| "Invalid HTTP header name")?;
        if matches!(
            name.as_str(),
            "connection"
                | "content-length"
                | "cookie"
                | "host"
                | "proxy-authorization"
                | "transfer-encoding"
        ) {
            return Err("Forbidden HTTP header");
        }
        let val = value
            .as_str()
            .filter(|v| v.encode_utf16().count() <= 8192)
            .ok_or("Invalid HTTP header value")?;
        bytes += key.len() + val.len();
        if bytes > MAX_HEADER_BYTES {
            return Err("HTTP headers exceed size limit");
        }
        let mut header =
            HeaderValue::from_bytes(val.as_bytes()).map_err(|_| "Invalid HTTP header value")?;
        if name == AUTHORIZATION {
            header.set_sensitive(true);
        }
        headers.insert(name, header);
    }
    Ok(headers)
}

fn decode_body(body: &Json) -> Result<Vec<u8>, &'static str> {
    let data = body["data"].as_str().ok_or("Invalid HTTP body")?;
    let bytes = match body["encoding"].as_str() {
        Some("utf8") => data.as_bytes().to_vec(),
        Some("base64") => STANDARD.decode(data).map_err(|_| "Invalid base64 body")?,
        _ => return Err("Unsupported HTTP body encoding"),
    };
    if bytes.len() > MAX_REQUEST_BODY_BYTES {
        return Err("HTTP request body exceeds limit");
    }
    Ok(bytes)
}
