use super::*;

const IDLE: Duration = Duration::from_secs(120);

fn s3_client(allow_insecure: bool) -> Result<Client, TransportError> {
    let builder = Client::builder()
        .user_agent("Netcatty-GPUI/1.0")
        .connect_timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .danger_accept_invalid_certs(allow_insecure);
    crate::http_proxy::apply_http_network_proxy(builder)?
        .build()
        .map_err(|e| TransportError::Connect(format!("failed to build S3 client: {e}")))
}

// Refresh the deadline as the HTTP stack consumes the upload. A total
// request timeout or read_timeout would also limit a progressing PUT.
async fn send(
    mut request: reqwest::RequestBuilder,
    upload: Option<Vec<u8>>,
    idle: Duration,
) -> Result<reqwest::Response, TransportError> {
    let progress = std::sync::Arc::new(tokio::sync::Notify::new());
    if let Some(body) = upload {
        let signal = progress.clone();
        let len = body.len();
        let chunks = futures::stream::unfold(bytes::Bytes::from(body), move |mut data| {
            let signal = signal.clone();
            async move {
                if data.is_empty() {
                    return None;
                }
                let chunk = data.split_to(data.len().min(64 * 1024));
                signal.notify_one();
                Some((Ok::<_, std::io::Error>(chunk), data))
            }
        });
        request = request.header(reqwest::header::CONTENT_LENGTH, len)
            .body(reqwest::Body::wrap_stream(chunks));
    }
    let response = request.send();
    tokio::pin!(response);
    loop {
        tokio::select! {
            result = &mut response => return result.map_err(|e| TransportError::Connect(e.to_string())),
            _ = progress.notified() => (),
            _ = tokio::time::sleep(idle) => return Err(TransportError::Timeout("S3 request stalled".into())),
        }
    }
}

async fn download(mut response: reqwest::Response, idle: Duration) -> Result<Vec<u8>, TransportError> {
    let mut data = Vec::new();
    while let Some(chunk) = tokio::time::timeout(idle, response.chunk())
        .await
        .map_err(|_| TransportError::Timeout("S3 download stalled".into()))?
        .map_err(|e| TransportError::Io(e.to_string()))?
    {
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

pub struct S3SyncProvider {
    pub(super) client: Client,
    pub(super) endpoint: String,
    pub(super) region: String,
    pub(super) bucket: String,
    pub(super) object_key: String,
    pub(super) access_key_id: String,
    pub(super) secret_access_key: String,
    pub(super) session_token: Option<HeaderValue>,
    pub(super) force_path_style: bool,
}

impl S3SyncProvider {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        endpoint: String,
        region: String,
        bucket: String,
        object_key: String,
        access_key_id: String,
        secret_access_key: String,
        force_path_style: bool,
    ) -> Result<Self, TransportError> {
        Ok(Self {
            // A signed object request and its temporary credential belong to this endpoint.
            client: s3_client(false)?,
            endpoint: endpoint.trim_end_matches('/').to_string(),
            region,
            bucket,
            object_key: object_key.trim_start_matches('/').to_string(),
            access_key_id,
            secret_access_key,
            session_token: None,
            force_path_style,
        })
    }

    /// Enable or disable accepting self-signed / invalid TLS certificates (SYNC-02).
    pub fn with_allow_insecure(mut self, allow_insecure: bool) -> Result<Self, TransportError> {
        self.client = s3_client(allow_insecure)?;
        Ok(self)
    }

    pub fn with_session_token(mut self, token: Option<&str>) -> Result<Self, TransportError> {
        self.session_token = token.map(|token| {
            let mut header = HeaderValue::from_str(token)
                .map_err(|_| TransportError::Auth("Invalid S3 session token".into()))?;
            header.to_str().map_err(|_| TransportError::Auth("Invalid S3 session token".into()))?;
            header.set_sensitive(true);
            Ok::<_, TransportError>(header)
        }).transpose()?;
        Ok(self)
    }

    pub(super) fn build_object_url(&self, key: &str) -> Result<(String, String, String), TransportError> {
        let parsed = url::Url::parse(&self.endpoint)
            .map_err(|e| TransportError::Protocol(format!("Invalid S3 endpoint: {e}")))?;
        let base = parsed.host_str().ok_or_else(|| TransportError::Protocol("S3 endpoint missing host".into()))?;
        // A dotted bucket is not covered by a single-label TLS wildcard. The
        // original SDK also uses path addressing for IP endpoints and non-DNS bucket names.
        let dns_bucket = (3..=63).contains(&self.bucket.len())
            && self.bucket.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && !self.bucket.starts_with('-') && !self.bucket.ends_with('-');
        let virtual_host = !self.force_path_style && dns_bucket && matches!(parsed.host(), Some(url::Host::Domain(_)));
        let mut host = if virtual_host { format!("{}.{base}", self.bucket) } else { base.to_owned() };
        if let Some(port) = parsed.port() { host.push_str(&format!(":{port}")); }
        let mut uri = parsed.path().trim_end_matches('/').to_owned();
        if !virtual_host {
            uri.push('/');
            uri.push_str(&s3_encode_path(&self.bucket));
        }
        uri.push('/');
        uri.push_str(&s3_encode_path(key));
        Ok((format!("{}://{host}{uri}", parsed.scheme()), host, uri))
    }

    /// Sign an S3 HTTP request using AWS Signature Version 4.
    pub fn sign_sigv4(
        &self,
        method: &str,
        host: &str,
        canonical_uri: &str,
        canonical_query: &str,
        payload: &[u8],
        amz_date: &str,
    ) -> Result<HeaderMap, TransportError> {
        let date_stamp = amz_date.get(..8).ok_or_else(|| TransportError::Protocol("Invalid S3 signing date".into()))?;
        let payload_hash = sha256_hex(payload);
        let mut canonical_headers = format!(
            "host:{host}\nx-amz-content-sha256:{payload_hash}\nx-amz-date:{amz_date}\n"
        );
        let mut signed_headers = String::from("host;x-amz-content-sha256;x-amz-date");
        if let Some(token) = &self.session_token {
            let token = token.to_str().map_err(|_| TransportError::Auth("Invalid S3 session token".into()))?;
            canonical_headers.push_str(&format!("x-amz-security-token:{token}\n"));
            signed_headers.push_str(";x-amz-security-token");
        }
        let canonical_req = format!(
            "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
        );
        let credential_scope = format!("{date_stamp}/{}/s3/aws4_request", self.region);
        let string_to_sign = format!(
            "AWS4-HMAC-SHA256\n{amz_date}\n{credential_scope}\n{}",
            sha256_hex(canonical_req.as_bytes())
        );

        let k_date = hmac_sha256(
            format!("AWS4{}", self.secret_access_key).as_bytes(),
            date_stamp.as_bytes(),
        );
        let k_region = hmac_sha256(&k_date, self.region.as_bytes());
        let k_service = hmac_sha256(&k_region, b"s3");
        let k_signing = hmac_sha256(&k_service, b"aws4_request");
        let signature = hex_lower(&hmac_sha256(&k_signing, string_to_sign.as_bytes()));

        let auth = format!(
            "AWS4-HMAC-SHA256 Credential={}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}",
            self.access_key_id
        );

        let mut headers = HeaderMap::new();
        let mut signature = HeaderValue::from_str(&auth).map_err(|_| TransportError::Auth("Invalid S3 signing credentials".into()))?;
        signature.set_sensitive(true);
        headers.insert(AUTHORIZATION, signature);
        if let Some(token) = &self.session_token {
            headers.insert("x-amz-security-token", token.clone());
        }
        headers.insert("x-amz-date", HeaderValue::from_str(amz_date).map_err(|_| TransportError::Protocol("Invalid S3 signing date".into()))?);
        headers.insert(
            "x-amz-content-sha256",
            HeaderValue::from_str(&payload_hash).unwrap(),
        );
        Ok(headers)
    }
}

pub(super) fn s3_encode_path(value: &str) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            output.push(char::from(byte));
        } else {
            write!(output, "%{byte:02X}").expect("writing to a string");
        }
    }
    output
}

pub(super) fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC key");
    mac.update(msg);
    mac.finalize().into_bytes().to_vec()
}

#[async_trait]
impl CloudSyncService for S3SyncProvider {
    fn provider(&self) -> CloudProviderKind {
        CloudProviderKind::S3
    }

    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError> {
        let (url, host, uri) = self.build_object_url(&self.object_key)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = self.sign_sigv4("HEAD", &host, &uri, "", &[], &amz_date)?;
        let resp = send(self.client.head(url).headers(headers), None, IDLE).await?;
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "S3 access denied: HTTP 403 checking backup in bucket {} ({})",
                self.bucket, self.region
            )));
        }
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Protocol(format!(
                "S3 backup file check failed: HTTP {}",
                resp.status()
            )));
        }
        Ok(ProviderAccountInfo {
            provider: CloudProviderKind::S3,
            account_name: Some(format!("{} ({})", self.bucket, self.region)),
            endpoint: Some(self.endpoint.clone()),
        })
    }

    async fn pull(&self) -> Result<Option<SyncedFile>, TransportError> {
        let (url, host, uri) = self.build_object_url(&self.object_key)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = self.sign_sigv4("GET", &host, &uri, "", &[], &amz_date)?;
        let resp = send(self.client.get(url).headers(headers), None, IDLE).await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "S3 GET failed: HTTP {}",
                resp.status()
            )));
        }
        let bytes = download(resp, IDLE).await?;
        let text = String::from_utf8_lossy(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes));
        if text.trim().is_empty() {
            return Ok(None);
        }
        let file: SyncedFile = serde_json::from_str(&text)
            .map_err(|e| TransportError::Protocol(format!("invalid S3 SyncedFile JSON: {e}")))?;
        Ok(Some(file))
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError> {
        let body = serde_json::to_vec(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let (url, host, uri) = self.build_object_url(&self.object_key)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let mut headers = self.sign_sigv4("PUT", &host, &uri, "", &body, &amz_date)?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let resp = send(self.client.put(url).headers(headers), Some(body), IDLE).await?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "S3 PUT failed: HTTP {}",
                resp.status()
            )));
        }
        Ok(self.object_key.clone())
    }

    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError> {
        let (url, host, uri) = self.build_object_url(&self.object_key)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = self.sign_sigv4("HEAD", &host, &uri, "", &[], &amz_date)?;
        let resp = send(self.client.head(url).headers(headers), None, IDLE).await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "S3 HEAD object failed: HTTP {}",
                resp.status()
            )));
        }
        let etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(ToString::to_string);
        let size = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());
        Ok(vec![CloudSyncObjectInfo {
            id: self.object_key.clone(),
            name: self.object_key.clone(),
            etag,
            size,
            updated_at: None,
        }])
    }

    async fn delete(&self, resource_id: &str) -> Result<(), TransportError> {
        let (url, host, uri) = self.build_object_url(resource_id)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = self.sign_sigv4("DELETE", &host, &uri, "", &[], &amz_date)?;
        let resp = send(self.client.delete(url).headers(headers), None, IDLE).await?;
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "S3 DELETE failed: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    fn supports_multi_object(&self) -> bool {
        true
    }

    async fn get_object(&self, relative_key: &str) -> Result<Option<Vec<u8>>, TransportError> {
        let key = sibling_object_path(&self.object_key, relative_key)?;
        let (url, host, uri) = self.build_object_url(&key)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let headers = self.sign_sigv4("GET", &host, &uri, "", &[], &amz_date)?;
        let resp = send(self.client.get(url).headers(headers), None, IDLE).await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "S3 sibling GET failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        let bytes = download(resp, IDLE).await?;
        if bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(bytes))
    }

    async fn put_object(&self, relative_key: &str, bytes: &[u8]) -> Result<(), TransportError> {
        let key = sibling_object_path(&self.object_key, relative_key)?;
        let (url, host, uri) = self.build_object_url(&key)?;
        let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
        let mut headers = self.sign_sigv4("PUT", &host, &uri, "", bytes, &amz_date)?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let resp = send(
            self.client.put(url).headers(headers),
            Some(bytes.to_vec()),
            IDLE,
        )
        .await?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "S3 sibling PUT failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn delete_object(&self, relative_key: &str) -> Result<(), TransportError> {
        let key = sibling_object_path(&self.object_key, relative_key)?;
        self.delete(&key).await
    }

    async fn list_objects(&self, prefix: &str) -> Result<Vec<String>, TransportError> {
        let (base_prefix, full_prefix) = sibling_object_prefix(&self.object_key, prefix)?;
        let parsed = url::Url::parse(&self.endpoint)
            .map_err(|e| TransportError::Protocol(format!("Invalid S3 endpoint: {e}")))?;
        let base = parsed
            .host_str()
            .ok_or_else(|| TransportError::Protocol("S3 endpoint missing host".into()))?;
        let dns_bucket = (3..=63).contains(&self.bucket.len())
            && self
                .bucket
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            && !self.bucket.starts_with('-')
            && !self.bucket.ends_with('-');
        let virtual_host = !self.force_path_style
            && dns_bucket
            && matches!(parsed.host(), Some(url::Host::Domain(_)));
        let mut host = if virtual_host {
            format!("{}.{base}", self.bucket)
        } else {
            base.to_owned()
        };
        if let Some(port) = parsed.port() {
            host.push_str(&format!(":{port}"));
        }
        let mut uri = parsed.path().trim_end_matches('/').to_owned();
        if !virtual_host {
            uri.push('/');
            uri.push_str(&s3_encode_path(&self.bucket));
        }
        if uri.is_empty() {
            uri.push('/');
        }
        let encoded_prefix = encode_uri_component(&full_prefix);
        let mut out = Vec::new();
        let mut continuation_token: Option<String> = None;
        for _ in 0..50 {
            // AWS SigV4 requires canonical query parameters sorted lexicographically by key.
            let canonical_query = match &continuation_token {
                Some(token) => format!(
                    "continuation-token={}&list-type=2&prefix={encoded_prefix}",
                    encode_uri_component(token)
                ),
                None => format!("list-type=2&prefix={encoded_prefix}"),
            };
            let url = format!("{}://{host}{uri}?{canonical_query}", parsed.scheme());
            let amz_date = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
            let headers =
                self.sign_sigv4("GET", &host, &uri, &canonical_query, &[], &amz_date)?;
            let resp = send(self.client.get(url).headers(headers), None, IDLE).await?;
            if resp.status() == StatusCode::NOT_FOUND {
                return Ok(out);
            }
            if !resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "S3 ListObjectsV2 failed: HTTP {}",
                    resp.status()
                )));
            }
            let xml = String::from_utf8_lossy(&download(resp, IDLE).await?).into_owned();
            let (page_keys, next_token) = parse_s3_list_objects_v2_xml(&xml, &base_prefix)?;
            for rel in page_keys {
                if !out.iter().any(|x| x == &rel) {
                    out.push(rel);
                }
            }
            match next_token {
                Some(token) => continuation_token = Some(token),
                None => break,
            }
        }
        Ok(out)
    }
}

/// Parse an S3 `ListObjectsV2` XML response with proper XML entity decoding for
/// `<Key>`, `<IsTruncated>`, and `<NextContinuationToken>`.
pub(super) fn parse_s3_list_objects_v2_xml(
    xml: &str,
    base_prefix: &str,
) -> Result<(Vec<String>, Option<String>), TransportError> {
    let trimmed = xml.trim_start_matches('\u{feff}').trim();
    let doc = roxmltree::Document::parse(trimmed)
        .map_err(|_| TransportError::Protocol("Invalid S3 ListObjectsV2 XML response".into()))?;
    let mut keys = Vec::new();
    let mut truncated = false;
    let mut next_token: Option<String> = None;

    for child in doc.root_element().children().filter(|n| n.is_element()) {
        let tag = child.tag_name().name();
        if tag.eq_ignore_ascii_case("Contents") {
            for key_node in child
                .children()
                .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("Key"))
            {
                let key: String = key_node
                    .children()
                    .filter(|n| n.is_text())
                    .filter_map(|n| n.text())
                    .collect();
                if let Some(rel) = key.strip_prefix(base_prefix) {
                    if validate_relative_object_key(rel).is_ok() && !keys.iter().any(|x| x == rel) {
                        keys.push(rel.to_owned());
                    }
                }
            }
        } else if tag.eq_ignore_ascii_case("IsTruncated") {
            let val: String = child
                .children()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            truncated = val.trim().eq_ignore_ascii_case("true");
        } else if tag.eq_ignore_ascii_case("NextContinuationToken") {
            let val: String = child
                .children()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            let trimmed_tok = val.trim();
            if !trimmed_tok.is_empty() {
                next_token = Some(trimmed_tok.to_owned());
            }
        }
    }

    Ok((keys, truncated.then_some(next_token).flatten()))
}

// ---------------------------------------------------------------------------
// 4. Google Drive v3 Sync Provider
// ---------------------------------------------------------------------------


#[cfg(test)]
mod timing_tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn s3_progress_renews_deadline_and_a_stalled_body_times_out() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let peer = tokio::spawn(async move {
            for stall in [false, true] {
                let (mut socket, _) = server.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\na").await.unwrap();
                if stall {
                    std::future::pending::<()>().await;
                }
                for byte in b"bcdef" {
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    socket.write_u8(*byte).await.unwrap();
                }
            }
        });
        crate::init_tls_crypto_provider();
        let client = Client::builder().no_proxy().build().unwrap();
        let idle = Duration::from_millis(200);
        let first = send(client.get(&url), None, idle).await.unwrap();
        assert_eq!(download(first, idle).await.unwrap(), b"abcdef");
        let second = send(client.get(&url), None, idle).await.unwrap();
        assert!(matches!(download(second, idle).await, Err(TransportError::Timeout(_))));
        peer.abort();
    }

    #[tokio::test]
    async fn s3_upload_retains_content_length_and_exact_bytes() {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", server.local_addr().unwrap());
        let body = vec![42; 150_000];
        let expected = body.clone();
        let peer = tokio::spawn(async move {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut header = Vec::new();
            while !header.ends_with(b"\r\n\r\n") {
                header.push(socket.read_u8().await.unwrap());
            }
            assert!(String::from_utf8(header).unwrap().to_lowercase().contains("content-length: 150000\r\n"));
            let mut received = vec![0; expected.len()];
            socket.read_exact(&mut received).await.unwrap();
            assert_eq!(received, expected);
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await.unwrap();
        });
        crate::init_tls_crypto_provider();
        let client = Client::builder().no_proxy().build().unwrap();
        send(client.put(url), Some(body), Duration::from_secs(2)).await.unwrap();
        peer.await.unwrap();
    }
}
