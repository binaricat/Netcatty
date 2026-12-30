use super::*;

pub(super) struct Api {
    http: reqwest::Client,
    base: url::Url,
    directory: String,
    pub(super) password: String,
}

impl Api {
    pub(super) fn new(base: &str, directory: &str) -> Result<Self, String> {
        crate::init_tls_crypto_provider();
        let http = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(3))
            .build()
            .map_err(|_| HTTP_ERROR)?;
        Ok(Self {
            http,
            base: url::Url::parse(base).map_err(|_| HTTP_ERROR)?,
            directory: directory.into(),
            password: Uuid::new_v4().simple().to_string(),
        })
    }
    fn request(
        &self,
        method: Method,
        path: &[&str],
        auth: bool,
    ) -> Result<reqwest::RequestBuilder, String> {
        let mut url = self.base.clone();
        {
            let mut parts = url.path_segments_mut().map_err(|_| HTTP_ERROR)?;
            for segment in path {
                if !valid_id(segment) {
                    return Err(INVALID.into());
                }
                parts.push(segment);
            }
        }
        if path != ["global", "event"] {
            url.query_pairs_mut()
                .append_pair("directory", &self.directory);
        }
        let req = self.http.request(method, url);
        Ok(if auth {
            req.basic_auth("opencode", Some(&self.password))
        } else {
            req
        })
    }
    async fn json(&self, req: reqwest::RequestBuilder) -> Result<Value, String> {
        timeout(Duration::from_secs(8), async {
            let mut response = req.send().await.map_err(|_| HTTP_ERROR)?;
            if !response.status().is_success() {
                return Err(HTTP_ERROR.into());
            }
            let mut buf = Vec::new();
            while let Some(bytes) = response.chunk().await.map_err(|_| HTTP_ERROR)? {
                if buf.len() + bytes.len() > 1024 * 1024 {
                    return Err(INVALID.into());
                }
                buf.extend_from_slice(&bytes);
            }
            if buf.is_empty() {
                Ok(Value::Null)
            } else {
                serde_json::from_slice(&buf).map_err(|_| INVALID.into())
            }
        })
        .await
        .map_err(|_| HTTP_ERROR)?
    }
    pub(super) async fn post(&self, path: &[&str], body: Option<Value>) -> Result<Value, String> {
        let req = self.request(Method::POST, path, true)?;
        self.json(if let Some(value) = body {
            req.json(&value)
        } else {
            req
        })
        .await
    }
    pub(super) async fn turn(
        &self,
        request: &OpenCodeRequest<'_>,
        active: &mut Option<String>,
        tx: Option<&Sender<AiStreamChunk>>,
        on_thread: Option<&(dyn Fn(&str) + Send + Sync)>,
    ) -> Result<ExternalAgentTurn, String> {
        let unauth = self
            .request(Method::GET, &["question"], false)?
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .map_err(|_| HTTP_ERROR)?;
        if unauth.status() != reqwest::StatusCode::UNAUTHORIZED {
            return Err("OpenCode local authentication is required".into());
        }
        let questions = self
            .json(self.request(Method::GET, &["question"], true)?)
            .await?;
        if !questions.is_array() {
            return Err("OpenCode native questions unavailable".into());
        }
        let stream = timeout(
            Duration::from_secs(8),
            self.request(Method::GET, &["global", "event"], true)?
                .header("Accept", "text/event-stream")
                .send(),
        )
        .await
        .map_err(|_| HTTP_ERROR)?
        .map_err(|_| HTTP_ERROR)?;
        if !stream.status().is_success()
            || !stream
                .headers()
                .get("Content-Type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|s| {
                    s.split(';')
                        .next()
                        .unwrap_or("")
                        .trim()
                        .eq_ignore_ascii_case("text/event-stream")
                })
        {
            return Err(INVALID.into());
        }
        let id = if let Some(id) = request.resume_session_id {
            id.into()
        } else {
            let created = self
                .post(&["session"], Some(json!({"title":"Netcatty OpenCode"})))
                .await?;
            created["id"]
                .as_str()
                .filter(|s| valid_id(s))
                .ok_or(INVALID)?
                .to_owned()
        };
        *active = Some(id.clone());
        if let Some(save) = on_thread {
            save(&id)
        }
        let mut prompt = json!({"parts":[{"type":"text","text":request.prompt}]});
        if let Some(system) = request.system_context {
            prompt["system"] = json!(system);
        }
        if let Some((provider, model)) = request
            .model
            .and_then(|s| s.trim().split_once('/'))
            .filter(|(a, b)| !a.is_empty() && !b.is_empty())
        {
            prompt["model"] = json!({"providerID":provider,"modelID":model});
        }
        let response = self
            .post(&["session", &id, "prompt_async"], Some(prompt))
            .await?;
        if !response["error"].is_null() || response == false {
            return Err(HTTP_ERROR.into());
        }
        events::stream(self, stream, &id, request, tx).await
    }
}
