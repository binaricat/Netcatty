use super::*;
use http_auth::{DigestClient, PasswordParams};
use reqwest::{Request, RequestBuilder, Response, header::WWW_AUTHENTICATE};

fn challenge(response: &Response) -> Result<DigestClient, TransportError> {
    for value in response.headers().get_all(WWW_AUTHENTICATE) {
        let Ok(raw) = value.to_str() else { continue };
        let Ok(items) = http_auth::parse_challenges(raw) else {
            continue;
        };
        for item in items {
            if item.scheme.eq_ignore_ascii_case("digest") {
                if let Ok(client) = DigestClient::try_from(&item) {
                    return Ok(client);
                }
            }
        }
    }
    Err(TransportError::Auth(
        "WebDAV did not offer a supported Digest challenge".into(),
    ))
}

fn connection_error(error: reqwest::Error) -> TransportError {
    if error.is_timeout() {
        TransportError::Timeout("WebDAV request timed out".into())
    } else {
        TransportError::Connect(error.without_url().to_string())
    }
}

impl WebDavSyncProvider {
    pub fn with_digest(mut self, enabled: bool) -> Self {
        self.digest = enabled.then(|| Mutex::new(None));
        self
    }

    fn sign(&self, client: &mut DigestClient, request: &mut Request) -> Result<(), TransportError> {
        let invalid = || TransportError::Auth("Unable to authorize WebDAV Digest request".into());
        let url = request.url();
        let response = client
            .respond(&PasswordParams {
                username: self.username.as_deref().ok_or_else(invalid)?,
                password: self.password.as_deref().unwrap_or_default(),
                method: request.method().as_str(),
                uri: &url[url::Position::BeforePath..url::Position::AfterQuery],
                body: request
                    .body()
                    .map_or(Some(&[][..]), reqwest::Body::as_bytes),
            })
            .map_err(|_| invalid())?;
        let mut header = HeaderValue::from_str(&response).map_err(|_| invalid())?;
        header.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, header);
        Ok(())
    }

    pub(super) async fn send(&self, builder: RequestBuilder) -> Result<Response, TransportError> {
        let Some(state) = &self.digest else {
            let request = if let Some(token) = &self.bearer_token {
                builder.bearer_auth(token)
            } else if let Some(user) = &self.username {
                builder.basic_auth(user, self.password.as_deref())
            } else {
                builder
            };
            return request.send().await.map_err(connection_error);
        };
        let request = builder.build().map_err(connection_error)?;
        if self.bearer_token.is_some() || request.headers().contains_key(AUTHORIZATION) {
            return Err(TransportError::Auth(
                "Conflicting WebDAV credentials".into(),
            ));
        }

        // Never send an unsigned mutation, including a probe or its cleanup.
        if matches!(*request.method(), Method::PUT | Method::DELETE) && state.lock().is_none() {
            let response = self
                .client
                .head(request.url().clone())
                .send()
                .await
                .map_err(connection_error)?;
            if response.status() != StatusCode::UNAUTHORIZED {
                return Err(TransportError::Auth(
                    "WebDAV Digest challenge required before writing".into(),
                ));
            }
            state.lock().get_or_insert(challenge(&response)?);
        }
        // Keep the nonce count per provider, never across accounts or restarts.
        // Retry only explicit 401 challenges, never transport errors or failed preconditions.
        let mut refreshed = false;
        loop {
            let mut next = request.try_clone().ok_or_else(|| {
                TransportError::Protocol("WebDAV request body cannot be replayed".into())
            })?;
            let signed = {
                let mut guard = state.lock();
                if let Some(client) = guard.as_mut() {
                    self.sign(client, &mut next)?;
                    true
                } else {
                    false
                }
            };
            let response = self.client.execute(next).await.map_err(connection_error)?;
            if response.status() != StatusCode::UNAUTHORIZED {
                if !signed {
                    return Err(TransportError::Auth(
                        "WebDAV Digest challenge missing".into(),
                    ));
                }
                return Ok(response);
            }
            let client = challenge(&response)?;
            if signed && (refreshed || !client.stale()) {
                break;
            }
            *state.lock() = Some(client);
            refreshed = signed;
        }
        Err(TransportError::Auth(
            "WebDAV Digest authentication failed: HTTP 401".into(),
        ))
    }
}
