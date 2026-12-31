use super::*;

pub(super) fn encode_uri_component(value: &str) -> String {
    use std::fmt::Write;
    let mut output = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            output.push(char::from(byte));
        } else {
            write!(output, "%{byte:02X}").expect("writing to a string");
        }
    }
    output
}

fn escape_drive_query_literal(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

async fn drive_snapshot(
    resp: reqwest::Response,
    source: &str,
    target: String,
    google: Option<(&GoogleDriveSyncProvider, &str)>,
) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
    // A redirected download (e.g. a Graph CDN) may have an unrelated validator.
    let direct = resp.url().as_str() == source;
    if resp.status() == StatusCode::NOT_FOUND {
        return Ok((None, direct.then_some(WebDavCondition::http(target, None))));
    }
    if resp.status() == StatusCode::UNAUTHORIZED {
        return Err(TransportError::Auth(format!("Drive token expired: HTTP {}", resp.status())));
    }
    if resp.status() == StatusCode::FORBIDDEN {
        return Err(TransportError::Auth(format!("Drive API access denied or not enabled: HTTP {}", resp.status())));
    }
    if !resp.status().is_success() {
        return Err(TransportError::Io(format!("Drive pull failed: HTTP {}", resp.status())));
    }
    let tag = strong_etag(resp.headers()).filter(|_| direct);
    let bytes = resp.bytes().await.map_err(|e| TransportError::Io(e.to_string()))?;
    let file = serde_json::from_slice(&bytes).map_err(|e| TransportError::Protocol(e.to_string()))?;
    let condition = if let Some(etag) = tag {
        Some(WebDavCondition::http(target, Some((etag, bytes.len()))))
    } else if let Some((provider, id)) = google.filter(|_| direct) {
        provider.metadata_condition(id, &bytes).await
    } else {
        None
    };
    Ok((Some(file), condition))
}

pub(super) fn drive_write(request: reqwest::RequestBuilder, target: &str, condition: Option<&WebDavCondition>) -> Result<reqwest::RequestBuilder, TransportError> {
    let condition = condition.filter(|c| c.target == target && c.gist_revision.is_none()).ok_or_else(|| TransportError::Unsupported(
        "Drive upload stopped: no strong ETag for this backup. Review both copies.".into()))?;
    Ok(match &condition.existing {
        Some((tag, _)) => request.header(reqwest::header::IF_MATCH, tag),
        None => request.header(IF_NONE_MATCH, "*"),
    })
}

pub(super) fn check_drive_write(status: StatusCode) -> Result<(), TransportError> {
    if matches!(status, StatusCode::PRECONDITION_FAILED | StatusCode::CONFLICT) {
        return Err(TransportError::CloudConflict(status.as_u16()));
    }
    if status == StatusCode::UNAUTHORIZED {
        return Err(TransportError::Auth(format!("Drive token expired: HTTP {status}")));
    }
    if status == StatusCode::FORBIDDEN {
        return Err(TransportError::Auth(format!("Drive API access denied or not enabled: HTTP {status}")));
    }
    if !status.is_success() {
        return Err(TransportError::Io(format!("Drive push failed: HTTP {status}")));
    }
    Ok(())
}

pub struct GoogleDriveSyncProvider {
    pub(super) client: Client,
    pub(super) access_token: String,
    pub(super) file_id: Mutex<Option<String>>,
    pub(super) resolved_primary_name: Mutex<Option<String>>,
    pub(super) sibling_ids: Mutex<HashMap<String, String>>,
    pub(super) filename: String,
    pub(super) api_base: String,
}

impl GoogleDriveSyncProvider {
    #[cfg(feature = "sync-test")]
    pub fn with_loopback_port(mut self, port: u16) -> Self {
        self.api_base = format!("http://127.0.0.1:{port}");
        self
    }

    pub fn with_api_base(mut self, api_base: impl Into<String>) -> Self {
        self.api_base = api_base.into().trim_end_matches('/').to_string();
        self
    }

    pub fn new(access_token: String, file_id: Option<String>, filename: Option<String>) -> Result<Self, TransportError> {
        Ok(Self {
            client: build_http_client()?,
            access_token,
            file_id: Mutex::new(file_id.filter(|s| !s.is_empty())),
            resolved_primary_name: Mutex::new(None),
            sibling_ids: Mutex::new(HashMap::new()),
            filename: filename.unwrap_or_else(|| "netcatty-vault.json".into()),
            api_base: "https://www.googleapis.com".into(),
        })
    }

    /// Resolve the sibling namespace owner name bound to the selected primary Drive file.
    /// When a backup is selected by `file_id` (e.g. second-device credentials handoff where
    /// the local `filename` hint still defaults to `netcatty-vault.json`), fetch the primary's
    /// actual Drive `name` once and cache it so all shard GET/PUT/DELETE/LIST calls share the
    /// primary's real namespace.
    async fn primary_sibling_owner(&self) -> Result<String, TransportError> {
        if let Some(name) = self.resolved_primary_name.lock().clone() {
            return Ok(name);
        }
        let selected_id = self.file_id.lock().clone();
        let Some(id) = selected_id else {
            return Ok(self.filename.clone());
        };
        let url = format!(
            "{}/drive/v3/files/{}?fields=id,name",
            self.api_base,
            encode_uri_component(&id)
        );
        let resp = self
            .client
            .get(&url)
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "Google Drive token expired: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "Google Drive API is not enabled or access denied: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(self.filename.clone());
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "Google Drive primary metadata lookup failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        if let Some(name) = body
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            *self.resolved_primary_name.lock() = Some(name.to_owned());
            return Ok(name.to_owned());
        }
        Ok(self.filename.clone())
    }

    fn metadata_upload_url(&self, id: &str) -> String {
        format!("{}/upload/drive/v2/files/{}?uploadType=media", self.api_base, encode_uri_component(id))
    }

    // Drive media responses can omit ETag. The v2 File resource exposes
    // both the file ETag and the checksum in one read. Only accept that
    // validator for the exact bytes we reviewed and the matching v2 URL.
    // Failure must leave downloads usable, but never authorize a blind PUT.
    async fn metadata_condition(&self, id: &str, bytes: &[u8]) -> Option<WebDavCondition> {
        let url = format!("{}/drive/v2/files/{}?fields=id,etag,sha256Checksum",
            self.api_base, encode_uri_component(id));
        let response = self.client.get(&url)
            .header(AUTHORIZATION, self.bearer().ok()?)
            .timeout(Duration::from_secs(8))
            .send().await.ok()?;
        if response.url().as_str() != url || response.status() != StatusCode::OK {
            return None;
        }
        let meta: Value = response.json().await.ok()?;
        if meta.get("id")?.as_str()? != id
            || !meta.get("sha256Checksum")?.as_str()?.eq_ignore_ascii_case(&format!("{:x}", Sha256::digest(bytes)))
        {
            return None;
        }
        let mut headers = HeaderMap::new();
        headers.insert(ETAG, HeaderValue::from_str(meta.get("etag")?.as_str()?).ok()?);
        let etag = strong_etag(&headers)?;
        Some(WebDavCondition::http(self.metadata_upload_url(id), Some((etag, bytes.len()))))
    }

    pub(super) fn bearer(&self) -> Result<HeaderValue, TransportError> {
        HeaderValue::from_str(&format!("Bearer {}", self.access_token))
            .map_err(|e| TransportError::Auth(e.to_string()))
    }

    async fn find_app_data_file_id(&self, name: &str) -> Result<Option<String>, TransportError> {
        if let Some(id) = self.sibling_ids.lock().get(name).cloned() {
            return Ok(Some(id));
        }
        let query = format!("name = '{}'", escape_drive_query_literal(name));
        let mut url = url::Url::parse(&format!("{}/drive/v3/files", self.api_base))
            .map_err(|e| TransportError::Protocol(format!("Invalid Google Drive base URL: {e}")))?;
        url.query_pairs_mut()
            .append_pair("spaces", "appDataFolder")
            .append_pair("q", &query)
            .append_pair("fields", "files(id,name)");
        let resp = self
            .client
            .get(url)
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "Google Drive token expired: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "Google Drive API is not enabled or access denied: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "Google Drive sibling lookup failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let found = body
            .get("files")
            .and_then(Value::as_array)
            .and_then(|files| {
                files.iter().find_map(|f| {
                    (f.get("name").and_then(Value::as_str) == Some(name))
                        .then(|| f.get("id").and_then(Value::as_str).map(ToString::to_string))
                        .flatten()
                })
            });
        if let Some(id) = &found {
            self.sibling_ids.lock().insert(name.to_owned(), id.clone());
        }
        Ok(found)
    }
}

#[async_trait]
impl CloudSyncService for GoogleDriveSyncProvider {
    fn provider(&self) -> CloudProviderKind {
        CloudProviderKind::GoogleDrive
    }

    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError> {
        let resp = self
            .client
            .get(format!("{}/drive/v3/about?fields=user", self.api_base))
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Auth(format!(
                "Google Drive auth failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let name = body
            .get("user")
            .and_then(|u| u.get("emailAddress"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        Ok(ProviderAccountInfo {
            provider: CloudProviderKind::GoogleDrive,
            account_name: name,
            endpoint: Some(self.api_base.clone()),
        })
    }

    async fn pull(&self) -> Result<Option<SyncedFile>, TransportError> {
        Ok(self.pull_for_write().await?.0)
    }

    async fn pull_for_write(&self) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        let existing_id = self.file_id.lock().clone();
        let id = match existing_id {
            Some(id) => id,
            None => match self
                .list()
                .await?
                .into_iter()
                .find(|obj| obj.name == self.filename)
            {
                Some(obj) => {
                    *self.file_id.lock() = Some(obj.id.clone());
                    *self.resolved_primary_name.lock() = Some(obj.name);
                    obj.id
                }
                None => return Ok((None, None)),
            },
        };
        let encoded_id = encode_uri_component(&id);
        let source = format!("{}/drive/v3/files/{encoded_id}?alt=media", self.api_base);
        let resp = self
            .client
            .get(&source)
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        drive_snapshot(
            resp,
            &source,
            format!("{}/upload/drive/v3/files/{encoded_id}?uploadType=media", self.api_base),
            Some((self, &id)),
        )
        .await
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError> {
        self.push_checked(file, None).await
    }

    async fn push_checked(&self, file: &SyncedFile, condition: Option<&WebDavCondition>) -> Result<String, TransportError> {
        let body = serde_json::to_vec(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let existing = self.file_id.lock().clone();
        let resp = if let Some(ref id) = existing {
            let metadata_target = self.metadata_upload_url(id);
            let (method, target) = if condition.is_some_and(|c| c.target == metadata_target && c.existing.is_some()) {
                (Method::PUT, metadata_target)
            } else {
                (Method::PATCH, format!("{}/upload/drive/v3/files/{}?uploadType=media", self.api_base, encode_uri_component(id)))
            };
            drive_write(self.client.request(method, &target), &target, condition)?
                .header(AUTHORIZATION, self.bearer()?)
                .header(CONTENT_TYPE, "application/json")
                .body(body)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?
        } else {
            if condition.is_some() {
                return Err(TransportError::Unsupported("Drive file changed. Review again.".into()));
            }
            let boundary = format!("netcatty_gd_{}", uuid::Uuid::new_v4().simple());
            let meta = json!({ "name": self.filename, "parents": ["appDataFolder"] });
            let mut multipart = Vec::new();
            multipart.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: application/json\r\n\r\n",
                    meta
                )
                .as_bytes(),
            );
            multipart.extend_from_slice(&body);
            multipart.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());
            self.client
                .post(format!(
                    "{}/upload/drive/v3/files?uploadType=multipart",
                    self.api_base
                ))
                .header(AUTHORIZATION, self.bearer()?)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/related; boundary={boundary}"),
                )
                .body(multipart)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?
        };
        check_drive_write(resp.status())?;
        let json: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let id = json
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| TransportError::Protocol("missing Google Drive file id".into()))?
            .to_string();
        *self.file_id.lock() = Some(id.clone());
        if existing.is_none() {
            let created_name = json
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(&self.filename);
            *self.resolved_primary_name.lock() = Some(created_name.to_owned());
        }
        Ok(id)
    }

    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError> {
        let query = format!("name = '{}'", escape_drive_query_literal(&self.filename));
        let mut url = url::Url::parse(&format!("{}/drive/v3/files", self.api_base))
            .map_err(|e| TransportError::Protocol(format!("Invalid Google Drive base URL: {e}")))?;
        url.query_pairs_mut()
            .append_pair("spaces", "appDataFolder")
            .append_pair("q", &query)
            .append_pair("fields", "files(id,name,size,modifiedTime)");
        let resp = self
            .client
            .get(url)
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "Google Drive token expired: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "Google Drive API is not enabled or access denied: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "Google Drive list failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        Ok(body
            .get("files")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|f| {
                Some(CloudSyncObjectInfo {
                    id: f.get("id")?.as_str()?.to_string(),
                    name: f.get("name")?.as_str()?.to_string(),
                    etag: None,
                    size: f.get("size").and_then(Value::as_str).and_then(|s| s.parse().ok()),
                    updated_at: f
                        .get("modifiedTime")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                })
            })
            .collect())
    }

    async fn delete(&self, resource_id: &str) -> Result<(), TransportError> {
        let encoded_id = encode_uri_component(resource_id);
        let resp = self
            .client
            .delete(format!("{}/drive/v3/files/{encoded_id}", self.api_base))
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "Google Drive token expired: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "Google Drive API is not enabled or access denied: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "Google Drive delete failed: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    fn supports_multi_object(&self) -> bool {
        true
    }

    async fn get_object(&self, relative_key: &str) -> Result<Option<Vec<u8>>, TransportError> {
        let owner_name = self.primary_sibling_owner().await?;
        let name = sibling_object_path(&owner_name, relative_key)?;
        let Some(id) = self.find_app_data_file_id(&name).await? else {
            return Ok(None);
        };
        let encoded_id = encode_uri_component(&id);
        let resp = self
            .client
            .get(format!("{}/drive/v3/files/{encoded_id}?alt=media", self.api_base))
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            self.sibling_ids.lock().remove(&name);
            return Ok(None);
        }
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "Google Drive token expired: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "Google Drive API access denied: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "Google Drive sibling GET failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        let bytes = resp.bytes().await.map_err(|e| TransportError::Io(e.to_string()))?;
        Ok((!bytes.is_empty()).then(|| bytes.to_vec()))
    }

    async fn put_object(&self, relative_key: &str, bytes: &[u8]) -> Result<(), TransportError> {
        let owner_name = self.primary_sibling_owner().await?;
        let name = sibling_object_path(&owner_name, relative_key)?;
        let existing = self.find_app_data_file_id(&name).await?;
        let resp = if let Some(id) = existing {
            self.client
                .patch(format!(
                    "{}/upload/drive/v3/files/{}?uploadType=media",
                    self.api_base,
                    encode_uri_component(&id)
                ))
                .header(AUTHORIZATION, self.bearer()?)
                .header(CONTENT_TYPE, "application/json")
                .body(bytes.to_vec())
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?
        } else {
            let boundary = format!("netcatty_gd_{}", uuid::Uuid::new_v4().simple());
            let meta = json!({ "name": name, "parents": ["appDataFolder"] });
            let mut multipart = Vec::new();
            multipart.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n--{boundary}\r\nContent-Type: application/json\r\n\r\n",
                    meta
                )
                .as_bytes(),
            );
            multipart.extend_from_slice(bytes);
            multipart.extend_from_slice(format!("\r\n--{boundary}--").as_bytes());
            self.client
                .post(format!(
                    "{}/upload/drive/v3/files?uploadType=multipart",
                    self.api_base
                ))
                .header(AUTHORIZATION, self.bearer()?)
                .header(
                    CONTENT_TYPE,
                    format!("multipart/related; boundary={boundary}"),
                )
                .body(multipart)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?
        };
        check_drive_write(resp.status())?;
        if let Ok(json) = resp.json::<Value>().await {
            if let Some(id) = json.get("id").and_then(Value::as_str) {
                self.sibling_ids.lock().insert(name, id.to_owned());
            }
        }
        Ok(())
    }

    async fn delete_object(&self, relative_key: &str) -> Result<(), TransportError> {
        let owner_name = self.primary_sibling_owner().await?;
        let name = sibling_object_path(&owner_name, relative_key)?;
        if let Some(id) = self.find_app_data_file_id(&name).await? {
            self.delete(&id).await?;
            self.sibling_ids.lock().remove(&name);
        }
        Ok(())
    }

    async fn list_objects(&self, prefix: &str) -> Result<Vec<String>, TransportError> {
        let owner_name = self.primary_sibling_owner().await?;
        let (base_prefix, full_prefix) = sibling_object_prefix(&owner_name, prefix)?;
        let query = format!(
            "name contains '{}'",
            escape_drive_query_literal(&full_prefix)
        );
        let mut out = Vec::new();
        let mut page_token: Option<String> = None;
        for _ in 0..50 {
            let mut url = url::Url::parse(&format!("{}/drive/v3/files", self.api_base))
                .map_err(|e| TransportError::Protocol(format!("Invalid Google Drive base URL: {e}")))?;
            {
                let mut pairs = url.query_pairs_mut();
                pairs
                    .append_pair("spaces", "appDataFolder")
                    .append_pair("q", &query)
                    .append_pair("pageSize", "1000")
                    .append_pair("fields", "nextPageToken,files(id,name)");
                if let Some(token) = &page_token {
                    pairs.append_pair("pageToken", token);
                }
            }
            let resp = self
                .client
                .get(url)
                .header(AUTHORIZATION, self.bearer()?)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?;
            if resp.status() == StatusCode::UNAUTHORIZED {
                return Err(TransportError::Auth(format!(
                    "Google Drive token expired: HTTP {}",
                    resp.status()
                )));
            }
            if !resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "Google Drive sibling list failed: HTTP {}",
                    resp.status()
                )));
            }
            let body: Value = resp
                .json()
                .await
                .map_err(|e| TransportError::Protocol(e.to_string()))?;
            let mut cache = self.sibling_ids.lock();
            for f in body
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let (Some(id), Some(name)) = (
                    f.get("id").and_then(Value::as_str),
                    f.get("name").and_then(Value::as_str),
                ) {
                    if name.starts_with(&full_prefix) {
                        cache.insert(name.to_owned(), id.to_owned());
                        if let Some(rel) = name.strip_prefix(&base_prefix) {
                            if validate_relative_object_key(rel).is_ok() {
                                out.push(rel.to_owned());
                            }
                        }
                    }
                }
            }
            drop(cache);
            let next = body
                .get("nextPageToken")
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
                .map(ToString::to_string);
            match next {
                Some(token) => page_token = Some(token),
                None => break,
            }
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// 5. OneDrive Microsoft Graph Sync Provider
// ---------------------------------------------------------------------------

pub struct OneDriveSyncProvider {
    pub(super) client: Client,
    download_client: Client,
    pub(super) access_token: String,
    pub(super) file_id: Mutex<Option<String>>,
    pub(super) filename: String,
    pub(super) graph_base: String,
    pub(super) not_found_retry_delays: Vec<Duration>,
}

impl OneDriveSyncProvider {
    pub(super) fn content_url(&self) -> String {
        format!("{}/me/drive/special/approot:/{}:/content", self.graph_base, s3_encode_path(&self.filename))
    }

    pub(super) fn item_metadata_url(&self) -> String {
        if let Some(id) = self.file_id.lock().clone() {
            format!("{}/me/drive/items/{}", self.graph_base, encode_uri_component(&id))
        } else {
            format!("{}/me/drive/special/approot:/{}", self.graph_base, s3_encode_path(&self.filename))
        }
    }

    #[cfg(feature = "sync-test")]
    pub fn with_loopback_port(mut self, port: u16) -> Self {
        self.graph_base = format!("http://127.0.0.1:{port}/v1.0");
        self.not_found_retry_delays = Vec::new();
        self
    }

    pub fn with_graph_base(mut self, graph_base: impl Into<String>) -> Self {
        self.graph_base = graph_base.into().trim_end_matches('/').to_string();
        self
    }

    pub fn with_file_id(self, file_id: Option<String>) -> Self {
        *self.file_id.lock() = file_id.filter(|s| !s.is_empty());
        self
    }

    pub fn with_not_found_retry_delays(mut self, delays: Vec<Duration>) -> Self {
        self.not_found_retry_delays = delays;
        self
    }

    pub fn new(access_token: String, filename: Option<String>) -> Result<Self, TransportError> {
        Ok(Self {
            // Follow Graph's download redirect explicitly, without the bearer token.
            client: build_http_client_with_tls(false, true, false)?,
            download_client: build_http_client()?,
            access_token,
            file_id: Mutex::new(None),
            filename: filename.unwrap_or_else(|| "netcatty-vault.json".into()),
            graph_base: "https://graph.microsoft.com/v1.0".into(),
            not_found_retry_delays: vec![Duration::from_millis(1500), Duration::from_millis(3000)],
        })
    }

    pub(super) fn bearer(&self) -> Result<HeaderValue, TransportError> {
        HeaderValue::from_str(&format!("Bearer {}", self.access_token))
            .map_err(|e| TransportError::Auth(e.to_string()))
    }

    // Always inspect the app-folder path used by PUT. A cached item ID
    // may still exist after its file was moved or replaced.
    async fn path_metadata(&self) -> Option<Value> {
        let url = format!("{}/me/drive/special/approot:/{}", self.graph_base, s3_encode_path(&self.filename));
        let response = self.client.get(url)
            .header(AUTHORIZATION, self.bearer().ok()?)
            .timeout(Duration::from_secs(8))
            .send().await.ok()?;
        if response.status() != StatusCode::OK {
            return None;
        }
        response.json().await.ok()
    }

    fn graph_revision(item: &Value) -> Option<(&str, String)> {
        let id = item.get("id")?.as_str()?.trim();
        if id.is_empty() {
            return None;
        }
        let mut headers = HeaderMap::new();
        headers.insert(ETAG, HeaderValue::from_str(item.get("eTag")?.as_str()?).ok()?);
        Some((id, strong_etag(&headers)?))
    }

    async fn graph_snapshot(
        &self,
        response: reqwest::Response,
        target: String,
    ) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        // The CDN's ETag is not a Graph write validator. Download the URL
        // issued together with the Graph revision, then recheck the path.
        let item = self.path_metadata().await.unwrap_or(Value::Null);
        let download = item.get("@microsoft.graph.downloadUrl")
            .and_then(Value::as_str).filter(|url| !url.is_empty());
        let revision = Self::graph_revision(&item);
        // Without a bundled download URL, obtain a fresh response *after*
        // reading the revision. The original redirect could refer to an older file.
        let response = if revision.is_some() && download.is_none() {
            self.client.get(&target)
                .header(AUTHORIZATION, self.bearer()?)
                .send().await.map_err(|e| TransportError::Connect(e.to_string()))?
        } else {
            response
        };
        let location = response.headers().get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok()).filter(|_| response.status().is_redirection());
        let media = if let Some(link) = download.or(location) {
            let url = url::Url::parse(link).ok()
                .filter(|url| url.scheme() == "https"
                    || (url.scheme() == "http" && url.host_str() == Some("127.0.0.1")
                        && self.graph_base.starts_with("http://127.0.0.1:")))
                .ok_or_else(|| TransportError::Protocol("Invalid OneDrive download URL".into()))?;
            self.download_client.get(url).send().await
                .map_err(|e| TransportError::Connect(e.without_url().to_string()))?
        } else {
            response
        };
        // An expired download link must never be treated as an empty drive.
        if media.status() != StatusCode::OK {
            return Err(TransportError::Io(format!("OneDrive download failed: HTTP {}", media.status())));
        }
        let bytes = media.bytes().await.map_err(|e| TransportError::Io(e.without_url().to_string()))?;
        let file = serde_json::from_slice(&bytes).map_err(|e| TransportError::Protocol(e.to_string()))?;
        let Some((id, tag)) = revision else {
            return Ok((Some(file), None));
        };
        let latest = self.path_metadata().await.unwrap_or(Value::Null);
        let Some((current_id, current_tag)) = Self::graph_revision(&latest) else {
            return Ok((Some(file), None));
        };
        if current_id != id || current_tag != tag {
            return Err(TransportError::Protocol("OneDrive snapshot changed during download. Review both copies.".into()));
        }
        Ok((Some(file), Some(WebDavCondition::http(target, Some((tag, bytes.len()))))))
    }

    /// Official `onedriveAuthBridge.cjs:217-264` + `OneDriveAdapter.ts:300-322` (`retryOnNotFound`):
    /// Fetches DriveItem metadata (with linear 404 backoff for Microsoft Graph eventual consistency),
    /// extracts `@microsoft.graph.downloadUrl`, and downloads the encrypted vault body WITHOUT
    /// forwarding the `Authorization: Bearer` header to the pre-authenticated download URL.
    pub async fn download_via_metadata(&self) -> Result<Option<SyncedFile>, TransportError> {
        let delays = self.not_found_retry_delays.clone();
        for attempt in 0..=delays.len() {
            let meta_url = self.item_metadata_url();
            let resp = self
                .client
                .get(&meta_url)
                .header(AUTHORIZATION, self.bearer()?)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?;
            if resp.status() == StatusCode::NOT_FOUND {
                if let Some(delay) = delays.get(attempt) {
                    if !delay.is_zero() {
                        tokio::time::sleep(*delay).await;
                    }
                    continue;
                }
                return Ok(None);
            }
            if resp.status() == StatusCode::UNAUTHORIZED {
                return Err(TransportError::Auth(format!(
                    "OneDrive token expired: HTTP {}",
                    resp.status()
                )));
            }
            if resp.status() == StatusCode::FORBIDDEN {
                return Err(TransportError::Auth(format!(
                    "OneDrive access denied: HTTP {}",
                    resp.status()
                )));
            }
            if !resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "OneDrive metadata lookup failed: HTTP {}",
                    resp.status()
                )));
            }
            let body: Value = resp
                .json()
                .await
                .map_err(|e| TransportError::Protocol(e.to_string()))?;
            if let Some(id) = body.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
                *self.file_id.lock() = Some(id.to_string());
            }
            if let Some(download_url) = body
                .get("@microsoft.graph.downloadUrl")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                // Intentionally omit Authorization header on pre-authenticated Graph download URLs.
                let dl_resp = self
                    .download_client
                    .get(download_url)
                    .send()
                    .await
                    .map_err(|e| TransportError::Connect(e.to_string()))?;
                if dl_resp.status() == StatusCode::NOT_FOUND {
                    if let Some(delay) = delays.get(attempt) {
                        if !delay.is_zero() {
                            tokio::time::sleep(*delay).await;
                        }
                        continue;
                    }
                    return Ok(None);
                }
                if !dl_resp.status().is_success() {
                    return Err(TransportError::Io(format!(
                        "OneDrive downloadUrl fetch failed: HTTP {}",
                        dl_resp.status()
                    )));
                }
                let bytes = dl_resp
                    .bytes()
                    .await
                    .map_err(|e| TransportError::Io(e.to_string()))?;
                let file: SyncedFile = serde_json::from_slice(&bytes)
                    .map_err(|e| TransportError::Protocol(e.to_string()))?;
                return Ok(Some(file));
            }
            if let Ok(file) = serde_json::from_value::<SyncedFile>(body) {
                return Ok(Some(file));
            }
            return self.pull_for_write().await.map(|(file, _)| file);
        }
        Ok(None)
    }
}

#[async_trait]
impl CloudSyncService for OneDriveSyncProvider {
    fn provider(&self) -> CloudProviderKind {
        CloudProviderKind::OneDrive
    }

    async fn test_connection(&self) -> Result<ProviderAccountInfo, TransportError> {
        let resp = self
            .client
            .get(format!("{}/me", self.graph_base))
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(TransportError::Auth(format!(
                "OneDrive auth failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let name = body
            .get("userPrincipalName")
            .or_else(|| body.get("displayName"))
            .and_then(Value::as_str)
            .map(ToString::to_string);
        Ok(ProviderAccountInfo {
            provider: CloudProviderKind::OneDrive,
            account_name: name,
            endpoint: Some(self.graph_base.clone()),
        })
    }

    async fn pull(&self) -> Result<Option<SyncedFile>, TransportError> {
        self.download_via_metadata().await
    }

    async fn pull_for_write(&self) -> Result<(Option<SyncedFile>, Option<WebDavCondition>), TransportError> {
        let target = self.content_url();
        let delays = self.not_found_retry_delays.clone();
        for attempt in 0..=delays.len() {
            let resp = self
                .client
                .get(&target)
                .header(AUTHORIZATION, self.bearer()?)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?;
            if resp.status() == StatusCode::NOT_FOUND {
                if let Some(delay) = delays.get(attempt) {
                    if !delay.is_zero() {
                        tokio::time::sleep(*delay).await;
                    }
                    continue;
                }
            }
            if matches!(resp.status().as_u16(), 301 | 302 | 303 | 307 | 308)
                || (resp.status() == StatusCode::OK && strong_etag(resp.headers()).is_none())
            {
                return self.graph_snapshot(resp, target).await;
            }
            return drive_snapshot(resp, &target, target.clone(), None).await;
        }
        Ok((None, Some(WebDavCondition::http(target, None))))
    }

    async fn push(&self, file: &SyncedFile) -> Result<String, TransportError> {
        let create = WebDavCondition::http(self.content_url(), None);
        self.push_checked(file, Some(&create)).await
    }

    async fn push_checked(&self, file: &SyncedFile, condition: Option<&WebDavCondition>) -> Result<String, TransportError> {
        let body = serde_json::to_vec(file)
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        let target = self.content_url();
        let resp = drive_write(self.client.put(&target), &target, condition)?
            .header(AUTHORIZATION, self.bearer()?)
            .header(CONTENT_TYPE, "application/json")
            .body(body)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        check_drive_write(resp.status())?;
        let json: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        if let Some(id) = json.get("id").and_then(Value::as_str).filter(|s| !s.is_empty()) {
            *self.file_id.lock() = Some(id.to_string());
            return Ok(id.to_string());
        }
        Ok(self.filename.clone())
    }

    async fn list(&self) -> Result<Vec<CloudSyncObjectInfo>, TransportError> {
        let resp = self
            .client
            .get(format!(
                "{}/me/drive/special/approot/children",
                self.graph_base
            ))
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "OneDrive list failed: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() {
            return Err(TransportError::Io(format!(
                "OneDrive list failed: HTTP {}",
                resp.status()
            )));
        }
        let body: Value = resp
            .json()
            .await
            .map_err(|e| TransportError::Protocol(e.to_string()))?;
        Ok(body
            .get("value")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                Some(CloudSyncObjectInfo {
                    id: item.get("id")?.as_str()?.to_string(),
                    name: item.get("name")?.as_str()?.to_string(),
                    etag: item.get("eTag").and_then(Value::as_str).map(ToString::to_string),
                    size: item.get("size").and_then(Value::as_u64),
                    updated_at: item
                        .get("lastModifiedDateTime")
                        .and_then(Value::as_str)
                        .map(ToString::to_string),
                })
            })
            .collect())
    }

    async fn delete(&self, resource_id: &str) -> Result<(), TransportError> {
        let encoded_id = encode_uri_component(resource_id);
        let resp = self
            .client
            .delete(format!("{}/me/drive/items/{encoded_id}", self.graph_base))
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "OneDrive delete failed: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "OneDrive delete failed: HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    fn supports_multi_object(&self) -> bool {
        true
    }

    async fn get_object(&self, relative_key: &str) -> Result<Option<Vec<u8>>, TransportError> {
        let name = sibling_object_path(&self.filename, relative_key)?;
        let url = format!(
            "{}/me/drive/special/approot:/{}:/content",
            self.graph_base,
            s3_encode_path(&name)
        );
        let resp = self
            .client
            .get(&url)
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "OneDrive token expired: HTTP {}",
                resp.status()
            )));
        }
        if resp.status() == StatusCode::FORBIDDEN {
            return Err(TransportError::Auth(format!(
                "OneDrive access denied: HTTP {}",
                resp.status()
            )));
        }
        let media = if resp.status().is_redirection() {
            let Some(link) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                return Err(TransportError::Protocol(
                    "OneDrive redirect missing Location header".into(),
                ));
            };
            let parsed = url::Url::parse(link)
                .ok()
                .filter(|u| {
                    u.scheme() == "https"
                        || (u.scheme() == "http"
                            && u.host_str() == Some("127.0.0.1")
                            && self.graph_base.starts_with("http://127.0.0.1:"))
                })
                .ok_or_else(|| TransportError::Protocol("Invalid OneDrive download URL".into()))?;
            self.download_client
                .get(parsed)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.without_url().to_string()))?
        } else {
            resp
        };
        if media.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !media.status().is_success() {
            return Err(TransportError::Io(format!(
                "OneDrive sibling GET failed ({relative_key}): HTTP {}",
                media.status()
            )));
        }
        let bytes = media
            .bytes()
            .await
            .map_err(|e| TransportError::Io(e.without_url().to_string()))?;
        Ok((!bytes.is_empty()).then(|| bytes.to_vec()))
    }

    async fn put_object(&self, relative_key: &str, bytes: &[u8]) -> Result<(), TransportError> {
        let name = sibling_object_path(&self.filename, relative_key)?;
        let url = format!(
            "{}/me/drive/special/approot:/{}:/content",
            self.graph_base,
            s3_encode_path(&name)
        );
        let resp = self
            .client
            .put(&url)
            .header(AUTHORIZATION, self.bearer()?)
            .header(CONTENT_TYPE, "application/json")
            .body(bytes.to_vec())
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        check_drive_write(resp.status())
    }

    async fn delete_object(&self, relative_key: &str) -> Result<(), TransportError> {
        let name = sibling_object_path(&self.filename, relative_key)?;
        let url = format!(
            "{}/me/drive/special/approot:/{}",
            self.graph_base,
            s3_encode_path(&name)
        );
        let resp = self
            .client
            .delete(&url)
            .header(AUTHORIZATION, self.bearer()?)
            .send()
            .await
            .map_err(|e| TransportError::Connect(e.to_string()))?;
        if resp.status() == StatusCode::UNAUTHORIZED {
            return Err(TransportError::Auth(format!(
                "OneDrive token expired: HTTP {}",
                resp.status()
            )));
        }
        if !resp.status().is_success() && resp.status() != StatusCode::NOT_FOUND {
            return Err(TransportError::Io(format!(
                "OneDrive sibling DELETE failed ({relative_key}): HTTP {}",
                resp.status()
            )));
        }
        Ok(())
    }

    async fn list_objects(&self, prefix: &str) -> Result<Vec<String>, TransportError> {
        let (_base_prefix, _full_prefix) = sibling_object_prefix(&self.filename, prefix)?;
        let (dir, owner) = sibling_namespace(&self.filename);
        let owner_prefix = format!("{owner}{SIBLING_NAMESPACE_MARKER}");
        let match_prefix = format!("{owner_prefix}{prefix}");
        let base_origin = url::Url::parse(&self.graph_base)
            .map_err(|e| TransportError::Protocol(format!("Invalid OneDrive graph base: {e}")))?;
        let mut next_url = match dir {
            Some(d) => format!(
                "{}/me/drive/special/approot:/{}:/children?$top=1000",
                self.graph_base,
                s3_encode_path(d)
            ),
            None => format!(
                "{}/me/drive/special/approot/children?$top=1000",
                self.graph_base
            ),
        };
        let mut out = Vec::new();
        for _ in 0..50 {
            let resp = self
                .client
                .get(&next_url)
                .header(AUTHORIZATION, self.bearer()?)
                .send()
                .await
                .map_err(|e| TransportError::Connect(e.to_string()))?;
            if resp.status() == StatusCode::NOT_FOUND {
                return Ok(out);
            }
            if resp.status() == StatusCode::UNAUTHORIZED {
                return Err(TransportError::Auth(format!(
                    "OneDrive list failed: HTTP {}",
                    resp.status()
                )));
            }
            if !resp.status().is_success() {
                return Err(TransportError::Io(format!(
                    "OneDrive sibling list failed: HTTP {}",
                    resp.status()
                )));
            }
            let body: Value = resp
                .json()
                .await
                .map_err(|e| TransportError::Protocol(e.to_string()))?;
            for item in body
                .get("value")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(name) = item.get("name").and_then(Value::as_str) {
                    if name.starts_with(&match_prefix) {
                        if let Some(rel) = name.strip_prefix(&owner_prefix) {
                            if validate_relative_object_key(rel).is_ok()
                                && !out.iter().any(|x| x == rel)
                            {
                                out.push(rel.to_owned());
                            }
                        }
                    }
                }
            }
            let next_link = body
                .get("@odata.nextLink")
                .and_then(Value::as_str)
                .filter(|link| {
                    url::Url::parse(link).is_ok_and(|u| {
                        u.scheme() == base_origin.scheme()
                            && u.host_str() == base_origin.host_str()
                            && u.port_or_known_default() == base_origin.port_or_known_default()
                    })
                });
            match next_link {
                Some(link) => next_url = link.to_owned(),
                None => break,
            }
        }
        Ok(out)
    }
}

