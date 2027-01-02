use super::*;

fn body_error(error: reqwest::Error) -> TransportError {
    if error.is_timeout() {
        TransportError::Timeout("WebDAV response body timed out".into())
    } else {
        TransportError::Io(error.without_url().to_string())
    }
}

fn interrupted(error: &TransportError) -> bool {
    matches!(error, TransportError::Timeout(_) | TransportError::Cancelled)
}

/// Only a verified GET can authorize replacement or creation. Never serialized.
#[derive(Clone, PartialEq)]
pub struct WebDavCondition {
    pub(super) target: String,
    // None means a real 404. An existing file without a strong ETag gets no condition
    // unless `no_etag_fallback` is authorized for a server that emits no ETag header at all.
    pub(super) existing: Option<(String, usize)>,
    pub(super) gist_revision: Option<String>,
    pub(super) no_etag_fallback: bool,
}

impl WebDavCondition {
    pub fn replacement_fingerprint(&self) -> Option<String> {
        let (etag, len) = self.existing.as_ref()?;
        Some(sha256_hex(format!("{}\0{etag}\0{len}", self.target).as_bytes()))
    }

    /// Only a missing target permits an If-None-Match: * create.
    pub fn is_create(&self) -> bool {
        self.existing.is_none() && !self.no_etag_fallback && self.gist_revision.is_none()
    }

    pub(super) fn http(target: String, existing: Option<(String, usize)>) -> Self {
        Self { target, existing, gist_revision: None, no_etag_fallback: false }
    }
    pub(super) fn no_etag_fallback(target: String) -> Self {
        Self { target, existing: None, gist_revision: None, no_etag_fallback: true }
    }
    pub(super) fn gist(target: String, revision: String) -> Self {
        Self { target, existing: None, gist_revision: Some(revision), no_etag_fallback: false }
    }
}

pub(super) fn strong_etag(headers: &HeaderMap) -> Option<String> {
    let mut values = headers.get_all(ETAG).iter();
    let value = values.next()?.to_str().ok()?;
    let opaque = value.strip_prefix('"')?.strip_suffix('"')?;
    (values.next().is_none()
        && !opaque.is_empty()
        && opaque.bytes().all(|b| b == b'!' || (b'#'..=b'~').contains(&b)))
        .then(|| value.to_owned())
}

/// A token edit keeps the original connection's review key, not its secret.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct WebDavBearerScope {
    pub(super) target: [u8; 32],
    pub(super) key: [u8; 32],
}

impl WebDavBearerScope {
    pub fn same_target(&self, other: &Self) -> bool {
        self.target == other.target
    }

    pub fn new(url: &str, token: &str) -> Self {
        let target = review_target(url);
        Self {
            target: Sha256::digest(target.as_bytes()).into(),
            key: Sha256::digest(format!("{target}\0bearer\0{token}")).into(),
        }
    }
}

pub(super) fn review_target(url: &str) -> String {
    reqwest::Url::parse(url).map(|mut u| {
        u.set_fragment(None);
        u.to_string()
    }).unwrap_or_else(|_| url.to_owned())
}

pub struct WebDavSyncProvider {
    pub(super) client: Client,
    pub(super) base_url: String,
    pub(super) remote_path: String,
    pub(super) username: Option<String>,
    pub(super) password: Option<String>,
    pub(super) digest: Option<Mutex<Option<http_auth::DigestClient>>>,
    pub(super) bearer_token: Option<String>,
    pub(super) bearer_scope: Option<WebDavBearerScope>,
    pub(super) allow_replacing_fallback_when_no_etag: bool,
    pub(super) cache: Mutex<Option<(String, SyncedFile)>>,
    pub(super) sibling_isolation_verified: std::sync::atomic::AtomicBool,
}

impl WebDavSyncProvider {
    pub fn new(
        base_url: String,
        remote_path: String,
        username: Option<String>,
        password: Option<String>,
    ) -> Result<Self, TransportError> {
        Ok(Self {
            client: build_http_client_with_tls(false, true, true)?,
            base_url: base_url.trim_end_matches('/').to_string(),
            remote_path: remote_path.trim_start_matches('/').to_string(),
            username,
            password,
            digest: None,
            bearer_token: None,
            bearer_scope: None,
            allow_replacing_fallback_when_no_etag: false,
            cache: Mutex::new(None),
            sibling_isolation_verified: std::sync::atomic::AtomicBool::new(false),
        })
    }

    /// Enable or disable accepting self-signed / invalid TLS certificates (SYNC-02).
    pub fn with_allow_insecure(mut self, allow_insecure: bool) -> Result<Self, TransportError> {
        self.client = build_http_client_with_tls(allow_insecure, true, true)?;
        Ok(self)
    }

    /// Allow routing `push_checked()` through `push_replacing_fallback()` ONLY when a server
    /// returns `200 OK` with NO `ETag` header at all. Servers advertising strong ETags keep
    /// 100% strict CAS/412 behavior, and weak/empty/malformed ETags continue to fail closed.
    pub fn with_replacing_fallback_when_no_etag(mut self, enabled: bool) -> Self {
        self.allow_replacing_fallback_when_no_etag = enabled;
        self
    }

    pub(super) fn file_url(&self) -> String {
        format!("{}/{}", self.base_url, self.remote_path)
    }

    /// Build a sibling object URL anchored to the directory of `file_url()`, rejecting
    /// query strings, fragments, or directory targets (matching `check_conditional_put`).
    fn sibling_url(&self, relative_key: &str) -> Result<url::Url, TransportError> {
        validate_relative_object_key(relative_key)?;
        let unsupported = || {
            TransportError::Unsupported(
                "WebDAV sibling object isolation could not be verified.".into(),
            )
        };
        let mut target = url::Url::parse(&self.file_url()).map_err(|_| unsupported())?;
        if target.query().is_some() || target.fragment().is_some() || target.path().ends_with('/') {
            return Err(unsupported());
        }
        let (directory, name) = target.path().rsplit_once('/').ok_or_else(unsupported)?;
        if name.is_empty() {
            return Err(unsupported());
        }
        let original_path = target.path().to_owned();
        target.set_path(&format!(
            "{directory}/{name}{SIBLING_NAMESPACE_MARKER}{relative_key}"
        ));
        if target.path() == original_path {
            return Err(unsupported());
        }
        Ok(target)
    }

    /// Read-only probe verifying that unknown sibling URLs do not route to the existing
    /// primary backup before any mutating sibling PUT/DELETE is issued (mirroring the
    /// read-only isolation guard in `check_conditional_put`). Cached per provider instance.
    async fn verify_sibling_isolation(&self) -> Result<(), TransportError> {
        if self
            .sibling_isolation_verified
            .load(std::sync::atomic::Ordering::Acquire)
        {
            return Ok(());
        }
        let probe_key = format!("probe-{}.enc.json", uuid::Uuid::new_v4());
        let probe_url = self.sibling_url(&probe_key)?;
        let resp = self
            .send(
                self.client
                    .get(probe_url)
                    .header("Accept-Encoding", "identity")
                    .header("Cache-Control", "no-cache"),
            )
            .await?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            self.sibling_isolation_verified
                .store(true, std::sync::atomic::Ordering::Release);
            return Ok(());
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "WebDAV sibling isolation probe unauthorized: HTTP {status}"
            )));
        }
        if status.is_server_error() {
            return Err(TransportError::Io(format!(
                "WebDAV sibling isolation probe failed: HTTP {status}"
            )));
        }
        Err(TransportError::Unsupported(format!(
            "WebDAV endpoint did not isolate sibling object paths (probe returned HTTP {status}); refusing auxiliary shard write."
        )))
    }

    pub fn with_bearer_token(mut self, token: Option<String>) -> Self {
        self.bearer_token = token;
        self
    }

    pub fn with_bearer_scope(mut self, scope: Option<WebDavBearerScope>) -> Self {
        self.bearer_scope = scope;
        self
    }
}

impl WebDavSyncProvider {
    pub(super) async fn fetch(&self, conditional: bool) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        let target = self.file_url();
        let mut req = self.client.get(&target).header("Accept-Encoding", "identity");
        let cached = conditional.then(|| self.cache.lock().clone()).flatten();
        if !conditional {
            req = req.header("Cache-Control", "no-cache");
        }
        if let Some((etag, _)) = &cached {
            req = req.header(IF_NONE_MATCH, etag);
        }
        let resp = self.send(req).await?;

        // Regression guard #15 (#4683): avoid re-downloading unchanged WebDAV vaults
        if resp.status() == StatusCode::NOT_MODIFIED {
            return cached.map(|(_, file)| (Some(file), None)).ok_or_else(||
                TransportError::Protocol("WebDAV did not return the requested file for verification".into()));
        }
        if resp.status() == StatusCode::NOT_FOUND {
            *self.cache.lock() = None;
            return Ok((None, Some(WebDavCondition::http(target, None))));
        }
        if resp.status() != StatusCode::OK {
            return Err(TransportError::Io(format!(
                "WebDAV pull failed: HTTP {}",
                resp.status()
            )));
        }

        let has_etag_header = resp.headers().contains_key(ETAG);
        let etag = strong_etag(resp.headers());
        let bytes = resp.bytes().await.map_err(body_error)?;
        let text = std::str::from_utf8(&bytes).map_err(|e| TransportError::Protocol(e.to_string()))?;
        let file = parse_synced_file_json(text)?.ok_or_else(||
            TransportError::Protocol("WebDAV returned an empty file. Check the backup before syncing.".into()))?;
        *self.cache.lock() = etag.clone().map(|tag| (tag, file.clone()));
        let condition = if let Some(tag) = etag {
            Some(WebDavCondition::http(target, Some((tag, bytes.len()))))
        } else if !has_etag_header && self.allow_replacing_fallback_when_no_etag {
            Some(WebDavCondition::no_etag_fallback(target))
        } else {
            None
        };
        Ok((Some(file), condition))
    }

    // A server may silently ignore conditional headers. Test a deliberately false
    // condition on a disposable sibling, never on the user's backup.
    pub(super) async fn check_conditional_put(&self, target: &str, replacing: bool) -> Result<(), TransportError> {
        let unsupported = || TransportError::Unsupported(
            "WebDAV conditional PUT could not be verified. Upload stopped; check server support.".into());
        let mut probe = url::Url::parse(target).map_err(|_| unsupported())?;
        if probe.query().is_some() || probe.fragment().is_some() || probe.path().ends_with('/') {
            return Err(unsupported());
        }
        // Keep the suffix for servers routing by extension. A sibling cannot
        // establish that the exact target also honors the precondition.
        let (directory, name) = probe.path().rsplit_once('/').ok_or_else(unsupported)?;
        probe.set_path(&format!("{directory}/netcatty-{}-{name}", uuid::Uuid::new_v4()));
        // Some endpoints route every path to the same file. Refuse to probe those.
        let status = self.send(self.client.get(probe.clone()).header("Cache-Control", "no-cache")).await?.status();
        if status != StatusCode::NOT_FOUND {
            return Err(unsupported());
        }
        let body = format!(r#"{{"probe":"{}"}}"#, uuid::Uuid::new_v4());
        let put = || self.client.put(probe.clone()).header(CONTENT_TYPE, "application/json").body(body.clone());
        let created = self.send(put().header(IF_NONE_MATCH, "*")).await?;
        if created.status().is_server_error() {
            return Err(TransportError::Io(format!("WebDAV temp PUT failed: HTTP {}", created.status())));
        }
        // Some DAV servers return 200 for creation. Confirm our unique sibling
        // exists before interpreting a rejection as evidence of conditional PUT.
        let stored = match created.status() {
            StatusCode::CREATED => true,
            StatusCode::OK => match self.send(self.client.get(probe.clone()).header("Cache-Control", "no-cache")).await {
                Ok(response) if response.status() == StatusCode::OK => {
                    response.bytes().await.is_ok_and(|bytes| bytes == body.as_bytes())
                }
                _ => false,
            },
            _ => false,
        };
        if !stored {
            if created.status().is_success() {
                let _ = self.send(self.client.delete(probe)).await;
            }
            return Err(unsupported());
        }
        if created.headers().contains_key(ETAG) && strong_etag(created.headers()).is_none() {
            let _ = self.send(self.client.delete(probe)).await;
            return Err(unsupported());
        }
        let check = if replacing {
            put().header("If-Match", format!("\"{}\"", uuid::Uuid::new_v4()))
        } else {
            put().header(IF_NONE_MATCH, "*")
        };
        let result = self.send(check).await;
        let removed = self.send(self.client.delete(probe)).await;
        if !removed.is_ok_and(|r| r.status().is_success())
            || !result.is_ok_and(|r| r.status() == StatusCode::PRECONDITION_FAILED)
        {
            return Err(unsupported());
        }
        Ok(())
    }

    /// Read the exact byte length of a remote WebDAV file (`0` on 404) for space-padded writes (#2223).
    async fn read_remote_byte_length(&self, url: &str) -> Result<usize, TransportError> {
        let resp = self
            .send(
                self.client
                    .get(url)
                    .header("Accept-Encoding", "identity")
                    .header("Cache-Control", "no-cache"),
            )
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(0);
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "WebDAV byte-length read failed: HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(body_error)?;
        Ok(bytes.len())
    }

    /// Official `cloudSyncBridge.cjs:44-141` (`putWebdavFileReplacing`) compatibility path for
    /// WebDAV servers that do NOT support strong ETags or `If-Match` conditional PUT:
    /// 1. Atomic `.tmp` PUT (padded to any stale `.tmp` length) + WebDAV `MOVE` (`Overwrite: T`)
    ///    + strict verification GET (cleaning up `.tmp` on failure).
    /// 2. Fallback when `.tmp` PUT or `MOVE` fails: strict byte-length GET + space-padded PUT
    ///    + verification GET with up to 3 bounded retries if remote grew concurrently (#2223).
    ///
    /// Note: default `push_checked()` remains strict strong-ETag CAS; this method is only used
    /// when a server lacks ETag / conditional-PUT support.
    pub async fn push_replacing_fallback(&self, file: &SyncedFile) -> Result<String, TransportError> {
        let target = self.file_url();
        let body = serde_json::to_vec(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        *self.cache.lock() = None;

        // 1. Atomic `.tmp` PUT + MOVE (Overwrite: T) + strict verification GET (`11a2-005`).
        let tmp_url = format!("{target}.tmp");
        let tmp_ok = async {
            let existing_tmp_len = match self.read_remote_byte_length(&tmp_url).await {
                Ok(length) => length,
                Err(error) if interrupted(&error) => return Err(error),
                Err(_) => 0,
            };
            let tmp_body = pad_body_to_at_least(&body, existing_tmp_len);
            let put_resp = self
                .send(
                    self.client
                        .put(&tmp_url)
                        .header(CONTENT_TYPE, "application/json")
                        .body(tmp_body),
                )
                .await?;
            if !put_resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "WebDAV temp PUT failed: HTTP {}",
                    put_resp.status()
                )));
            }
            let move_method = Method::from_bytes(b"MOVE")
                .map_err(|e| TransportError::Protocol(e.to_string()))?;
            let move_resp = self
                .send(
                    self.client
                        .request(move_method, &tmp_url)
                        .header("Destination", &target)
                        .header("Overwrite", "T"),
                )
                .await?;
            if !move_resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "WebDAV MOVE failed: HTTP {}",
                    move_resp.status()
                )));
            }
            let verify_resp = self
                .send(
                    self.client
                        .get(&target)
                        .header("Accept-Encoding", "identity")
                        .header("Cache-Control", "no-cache"),
                )
                .await?;
            if verify_resp.status() != StatusCode::OK {
                return Err(TransportError::Protocol(format!(
                    "WebDAV MOVE verification failed: HTTP {}",
                    verify_resp.status()
                )));
            }
            let etag = strong_etag(verify_resp.headers());
            let remote_text = verify_resp
                .text()
                .await
                .map_err(body_error)?;
            if !remote_matches_uploaded_body(&remote_text, &body) {
                return Err(TransportError::Protocol(
                    "WebDAV MOVE verification body mismatch".into(),
                ));
            }
            if let Some(tag) = etag {
                *self.cache.lock() = Some((tag, file.clone()));
            }
            Ok(())
        }
        .await;

        match tmp_ok {
            Ok(()) => return Ok(self.remote_path.clone()),
            // A timeout or interruption is not evidence that the request was
            // rejected. In particular, MOVE may already have committed. Do not
            // delete or issue a second, unconditionally replacing write.
            Err(error) if interrupted(&error) => return Err(error),
            Err(_) => {}
        }
        // Best-effort cleanup of stale `.tmp` file before falling back, except
        // that a stalled cleanup must stop the round too.
        if let Err(error) = self.send(self.client.delete(&tmp_url)).await {
            if interrupted(&error) {
                return Err(error);
            }
        }

        // 2. Fallback: space-padded PUT + strict verification with up to 3 concurrent-growth retries (`11a2-006`).
        let mut min_length = self.read_remote_byte_length(&target).await?;
        for attempt in 0..3 {
            let padded = pad_body_to_at_least(&body, min_length);
            let put_resp = self
                .send(
                    self.client
                        .put(&target)
                        .header(CONTENT_TYPE, "application/json")
                        .body(padded.clone()),
                )
                .await?;
            if !put_resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "WebDAV fallback PUT failed: HTTP {}",
                    put_resp.status()
                )));
            }
            let verify_resp = self
                .send(
                    self.client
                        .get(&target)
                        .header("Accept-Encoding", "identity")
                        .header("Cache-Control", "no-cache"),
                )
                .await?;
            if verify_resp.status() != StatusCode::OK {
                return Err(TransportError::Protocol(format!(
                    "WebDAV fallback verification failed: HTTP {}",
                    verify_resp.status()
                )));
            }
            let etag = strong_etag(verify_resp.headers());
            let remote_bytes = verify_resp
                .bytes()
                .await
                .map_err(body_error)?;
            let remote_text = String::from_utf8_lossy(&remote_bytes);
            if remote_matches_uploaded_body(&remote_text, &body) {
                if let Some(tag) = etag {
                    *self.cache.lock() = Some((tag, file.clone()));
                }
                return Ok(self.remote_path.clone());
            }
            if remote_bytes.len() > padded.len() && attempt < 2 {
                min_length = remote_bytes.len();
                continue;
            }
            return Err(TransportError::Protocol(
                "WebDAV fallback upload verification failed: remote content mismatch".into(),
            ));
        }
        Err(TransportError::Protocol(
            "WebDAV fallback upload exhausted concurrent-growth retries".into(),
        ))
    }
}

/// Pad body with ASCII spaces (`0x20`) so non-truncating WebDAV PUTs cannot leave trailing garbage (#2223).
pub fn pad_body_to_at_least(body: &[u8], min_length: usize) -> Vec<u8> {
    if min_length <= body.len() {
        return body.to_vec();
    }
    let mut out = Vec::with_capacity(min_length);
    out.extend_from_slice(body);
    out.resize(min_length, b' ');
    out
}

/// Strict upload check (`cloudSyncBridge.cjs:55-59`): remote must start with exact body bytes
/// followed optionally by ASCII/Unicode whitespace only.
pub fn remote_matches_uploaded_body(remote_text: &str, body: &[u8]) -> bool {
    let Ok(body_text) = std::str::from_utf8(body) else {
        return false;
    };
    let Some(rest) = remote_text.strip_prefix(body_text) else {
        return false;
    };
    rest.chars().all(char::is_whitespace)
}

/// Recover trailing non-whitespace garbage left by legacy non-truncating WebDAV PUTs (#2223)
/// while still rejecting genuinely malformed JSON (`cloudSyncBridge.cjs:147-165`).
pub fn parse_synced_file_json(raw: &str) -> Result<Option<SyncedFile>, TransportError> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    if let Ok(file) = serde_json::from_str::<SyncedFile>(raw) {
        return Ok(Some(file));
    }
    let mut stream = serde_json::Deserializer::from_str(raw).into_iter::<SyncedFile>();
    match stream.next() {
        Some(Ok(file)) if stream.byte_offset() > 0 => Ok(Some(file)),
        Some(Err(e)) => Err(TransportError::Protocol(format!(
            "invalid WebDAV SyncedFile JSON: {e}"
        ))),
        _ => Err(TransportError::Protocol(
            "invalid WebDAV SyncedFile JSON".into(),
        )),
    }
}

// A missing vault file is normal on the first connection. A generic website or
// a directory that answers OPTIONS does not establish access to that file.
pub(super) fn validate_webdav_stat(xml: &str) -> Result<(), TransportError> {
    let malformed = || TransportError::Protocol("Invalid WebDAV file status".into());
    let document = roxmltree::Document::parse(xml).map_err(|_| malformed())?;
    let mut node = document.root_element();
    if node.tag_name().name() != "multistatus" {
        return Err(malformed());
    }
    for field in ["response", "propstat", "status"] {
        node = node.children().find(|child| child.is_element() && child.tag_name().name() == field)
            .ok_or_else(malformed)?;
    }
    let code = node.text().and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse::<u16>().ok()).ok_or_else(malformed)?;
    if code >= 400 && code != 404 {
        return Err(TransportError::Auth(format!("WebDAV file status: HTTP {code}")));
    }
    Ok(())
}

#[async_trait]
impl CloudSyncService for WebDavSyncProvider {
    fn webdav_review_id(&self) -> Option<String> {
        let target = review_target(&self.file_url());
        if let Some(token) = &self.bearer_token {
            let current = WebDavBearerScope::new(&target, token);
            let scope = self.bearer_scope.as_ref().filter(|s| s.same_target(&current)).unwrap_or(&current);
            return Some(hex_lower(&scope.key));
        }
        let (scheme, account) = match &self.username {
            Some(user) if self.digest.is_some() => ("digest", user.as_str()),
            Some(user) => ("basic", user.as_str()),
            None => ("anonymous", ""),
        };
        Some(sha256_hex(format!("{target}\0{scheme}\0{account}").as_bytes()))
    }

    fn provider(&self) -> CloudProviderKind {
        CloudProviderKind::WebDav
    }

    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError> {
        let method = Method::from_bytes(b"PROPFIND").unwrap();
        let response = self.send(self.client.request(method, self.file_url())
            .header("Depth", "0")
            .header("Accept", "text/plain,application/xml")).await?;
        let status = response.status();
        if status.is_success() {
            let body = response.text().await
                .map_err(body_error)?;
            validate_webdav_stat(&body)?;
        } else if status != StatusCode::NOT_FOUND {
            return Err(TransportError::Auth(format!("WebDAV connection test failed: HTTP {status}")));
        }
        Ok(ProviderAccountInfo {
            provider: CloudProviderKind::WebDav,
            account_name: self.username.clone(),
            endpoint: Some(self.base_url.clone()),
        })
    }

    async fn pull(&self) -> Result<Option<SyncedFile>,TransportError> {Ok(self.fetch(true).await?.0)}

    async fn pull_verified(&self) -> Result<Option<SyncedFile>,TransportError> {Ok(self.fetch(false).await?.0)}

    async fn pull_for_write(&self) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        self.fetch(false).await
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError> {
        self.push_checked(file, None).await
    }

    async fn push_checked(&self, file: &SyncedFile, condition: Option<&WebDavCondition>) -> Result<String, TransportError> {
        let target = self.file_url();
        let condition = condition.filter(|c| c.target == target && c.gist_revision.is_none()).ok_or_else(|| TransportError::Protocol(
            "WebDAV upload stopped. Review the target again; existing backups require a strong ETag.".into()))?;
        if condition.no_etag_fallback && self.allow_replacing_fallback_when_no_etag {
            return self.push_replacing_fallback(file).await.map_err(|error| {
                if interrupted(&error) {
                    // The checked-publication layer preserves its WebDAV review
                    // reservation on Protocol errors. A timeout could conceal
                    // a committed mutation, so automatic retry must not silently
                    // authorize a new, unconditional write.
                    TransportError::Protocol(format!(
                        "WebDAV upload could not be verified ({error}). Review both copies before retrying."
                    ))
                } else {
                    error
                }
            });
        }
        let body = serde_json::to_vec(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        self.check_conditional_put(&target, condition.existing.is_some()).await
            .map_err(|error| TransportError::WebDavProbe(error.to_string()))?;
        let put = self.client.put(&target).header(CONTENT_TYPE, "application/json");
        let request = match &condition.existing {
            Some((etag, len)) => put.header("If-Match", etag).body(pad_body_to_at_least(&body, *len)),
            None => put.header(IF_NONE_MATCH, "*").body(body.clone()),
        };
        *self.cache.lock() = None;
        let uncertain = || TransportError::Protocol(
            "WebDAV upload could not be verified. Review both copies before retrying.".into());
        let put_response = self.send(request).await.map_err(|_| uncertain())?;
        let status = put_response.status();
        if status == StatusCode::PRECONDITION_FAILED {
            return Err(TransportError::WebDavPreconditionFailed);
        }
        if status == StatusCode::CONFLICT {
            return Err(TransportError::Protocol(format!(
                "WebDAV push failed: HTTP {status}. Backup changed during upload. Review both copies again."
            )));
        }
        if !matches!(status, StatusCode::OK | StatusCode::CREATED | StatusCode::NO_CONTENT) {
            let message = format!("WebDAV push failed: HTTP {status}. Check conditional PUT support before retrying.");
            return Err(if status.is_server_error() {
                TransportError::Io(message)
            } else {
                TransportError::Protocol(message)
            });
        }
        let put_etag = if put_response.headers().contains_key(ETAG) {
            let tag = strong_etag(put_response.headers()).ok_or_else(|| {
                TransportError::Protocol(
                    "WebDAV upload verification failed: server returned an unreliable ETag. Review both copies again."
                        .into(),
                )
            })?;
            if condition.existing.as_ref().is_some_and(|(old, _)| old == &tag) {
                return Err(TransportError::Protocol(
                    "WebDAV upload verification failed: server did not advance the ETag after upload. Review both copies again."
                        .into(),
                ));
            }
            Some(tag)
        } else {
            None
        };
        // Apache can emit W/"..." for the first second after a DAV write.
        // Re-read once, without repeating PUT. Both bodies must match the upload,
        // and only a strong validator for the same opaque tag can enter the cache.
        let verify = || self.send(self.client.get(&target)
            .header("Accept-Encoding", "identity").header("Cache-Control", "no-cache"));
        let mut response = verify().await.map_err(|_| uncertain())?;
        let mut transient = None;
        let get_etag = loop {
            let tag = strong_etag(response.headers());
            let mut values = response.headers().get_all(ETAG).iter();
            let weak = values.next().and_then(|v| v.to_str().ok())
                .and_then(|v| v.strip_prefix("W/"))
                .filter(|v| v.starts_with('"') && v.ends_with('"') && v.len() > 2)
                .filter(|_| values.next().is_none()).map(str::to_owned);
            if tag.is_none() && (transient.is_some() || weak.is_none()) {
                return Err(TransportError::Protocol(
                    "WebDAV upload verification failed: server did not return a strong ETag. Review both copies again.".into()
                ));
            }
            if response.status() != StatusCode::OK || !remote_matches_uploaded_body(
                &response.text().await.map_err(|_| uncertain())?, &body)
            {
                return Err(TransportError::Protocol(
                    "WebDAV upload verification failed. Review both copies again.".into(),
                ));
            }
            if let Some(tag) = tag {
                if transient.is_some_and(|weak| weak != tag) {
                    return Err(TransportError::Protocol(
                        "WebDAV upload verification failed: ETag changed during verification. Review both copies again.".into(),
                    ));
                }
                break tag;
            }
            transient = weak;
            tokio::time::sleep(Duration::from_millis(1100)).await;
            response = verify().await.map_err(|_| uncertain())?;
        };
        if put_etag.as_ref().is_some_and(|tag| tag != &get_etag) {
            return Err(TransportError::Protocol(
                "WebDAV upload verification failed: ETag changed during verification. Review both copies again."
                    .into(),
            ));
        }
        if condition.existing.as_ref().is_some_and(|(old, _)| old == &get_etag) {
            return Err(TransportError::Protocol(
                "WebDAV upload verification failed: server did not advance the ETag after upload. Review both copies again."
                    .into(),
            ));
        }
        *self.cache.lock() = Some((get_etag, file.clone()));
        Ok(self.remote_path.clone())
    }

    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError> {
        let resp = self.send(self.client.head(self.file_url())).await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "WebDAV HEAD failed: HTTP {}",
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
            id: self.remote_path.clone(),
            name: self.remote_path.clone(),
            etag,
            size,
            updated_at: None,
        }])
    }

    async fn delete(&self, resource_id: &str) -> Result<(), TransportError> {
        let url = format!("{}/{}", self.base_url, resource_id.trim_start_matches('/'));
        let resp = self.send(self.client.delete(url)).await?;
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "WebDAV delete failed: HTTP {}",
                resp.status()
            )));
        }
        *self.cache.lock() = None;
        Ok(())
    }

    fn supports_multi_object(&self) -> bool {
        true
    }

    async fn get_object(&self, relative_key: &str) -> Result<Option<Vec<u8>>, TransportError> {
        let url = self.sibling_url(relative_key)?;
        let resp = self
            .send(
                self.client
                    .get(url)
                    .header("Accept-Encoding", "identity")
                    .header("Cache-Control", "no-cache"),
            )
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "WebDAV sibling GET failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp.bytes().await.map_err(body_error)?;
        if bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(bytes.to_vec()))
    }

    async fn put_object(&self, relative_key: &str, bytes: &[u8]) -> Result<(), TransportError> {
        self.verify_sibling_isolation().await?;
        let url = self.sibling_url(relative_key)?;
        let resp = self
            .send(
                self.client
                    .put(url)
                    .header(CONTENT_TYPE, "application/json")
                    .body(bytes.to_vec()),
            )
            .await?;
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "WebDAV sibling PUT failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn delete_object(&self, relative_key: &str) -> Result<(), TransportError> {
        self.verify_sibling_isolation().await?;
        let url = self.sibling_url(relative_key)?;
        let resp = self.send(self.client.delete(url)).await?;
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "WebDAV sibling DELETE failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn list_objects(&self, prefix: &str) -> Result<Vec<String>, TransportError> {
        let (_base_prefix, _full_prefix) = sibling_object_prefix(&self.remote_path, prefix)?;
        let (dir, _owner) = sibling_namespace(&self.remote_path);
        let dir_url = match dir {
            Some(d) => format!("{}/{}/", self.base_url, d.trim_matches('/')),
            None => format!("{}/", self.base_url),
        };
        let method = Method::from_bytes(b"PROPFIND").unwrap();
        let resp = self
            .send(
                self.client
                    .request(method, &dir_url)
                    .header("Depth", "1")
                    .header("Accept", "application/xml,text/xml"),
            )
            .await?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(Vec::new());
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "WebDAV PROPFIND list failed: HTTP {}",
                resp.status()
            )));
        }
        let xml = resp.text().await.map_err(body_error)?;
        parse_webdav_sibling_hrefs(&xml, &self.remote_path, prefix)
    }
}

/// Percent-decode a URL path segment to UTF-8 without altering `+` or malformed `%` sequences.
pub(super) fn percent_decode_path_segment(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_nibble(bytes[i + 1]), hex_nibble(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parse a WebDAV `PROPFIND` `multistatus` XML response, XML-unescaping and percent-decoding
/// each `<response>/<href>` leaf and the configured primary filename into the same UTF-8
/// representation before matching sibling object keys.
pub(super) fn parse_webdav_sibling_hrefs(
    xml: &str,
    remote_path: &str,
    prefix: &str,
) -> Result<Vec<String>, TransportError> {
    let (_dir, owner) = sibling_namespace(remote_path);
    let normalized_owner = percent_decode_path_segment(owner);
    let owner_prefix = format!("{normalized_owner}{SIBLING_NAMESPACE_MARKER}");
    let match_prefix = format!("{owner_prefix}{prefix}");

    let trimmed = xml.trim_start_matches('\u{feff}').trim();
    let doc = roxmltree::Document::parse(trimmed)
        .map_err(|_| TransportError::Protocol("Invalid WebDAV PROPFIND listing XML".into()))?;
    let mut out = Vec::new();
    for response in doc
        .root_element()
        .children()
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("response"))
    {
        for href_node in response
            .children()
            .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case("href"))
        {
            let raw_href: String = href_node
                .children()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            let href = raw_href.trim();
            let path = if let Ok(parsed) = url::Url::parse(href) {
                parsed.path().to_owned()
            } else {
                href.split(&['?', '#'][..]).next().unwrap_or("").to_owned()
            };
            let raw_leaf = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
            let decoded_leaf = percent_decode_path_segment(raw_leaf);
            if decoded_leaf.starts_with(&match_prefix) {
                if let Some(rel) = decoded_leaf.strip_prefix(&owner_prefix) {
                    if validate_relative_object_key(rel).is_ok() && !out.iter().any(|x| x == rel) {
                        out.push(rel.to_owned());
                    }
                }
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 3. S3 / S3-Compatible Sync Provider (AWS SigV4)
// ---------------------------------------------------------------------------
