//! Pin both providers for the entire exchange. Only opaque credential references
//! cross a runtime boundary. Challenge answers go through the host dialog queue.
use super::*;
use netcatty_domain::models::PluginConnectionConfig;
use qjs::provider::Session;
use std::sync::LazyLock;
use zeroize::Zeroizing;

static VALIDATE: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| package::validator("ConnectionValidateResult"));
static PROBE: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| package::validator("ConnectionProbeResult"));
static AUTH: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| package::validator("AuthenticationResult"));

impl DefaultPluginHostService {
    pub async fn check_connection(
        &self,
        item: HostProvider,
        configuration: Value,
        probe: bool,
        stop: CancellationToken,
    ) -> Result<Value, TransportError> {
        let _permit = self
            .command_slots
            .try_acquire()
            .map_err(|_| invalid("Too many pending plugin requests"))?;
        if stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let payload = json!({"configuration":configuration});
        if payload.to_string().len() > 128 * 1024 {
            return Err(invalid("Configuration too large"));
        }
        let session = self.provider_session(&item, "connection")?;
        let (operation, validator) = if probe {
            ("probe", &*PROBE)
        } else {
            ("validateConfiguration", &*VALIDATE)
        };
        let result = session.invoke(operation, payload, None, &stop).await?;
        if !validator.is_valid(&result) {
            return Err(invalid("Invalid connection check result"));
        }
        Ok(result)
    }

    pub(super) async fn connection_session(
        &self,
        config: &PluginConnectionConfig,
        stop: &CancellationToken,
    ) -> Result<(Session, Option<Value>), TransportError> {
        let _permit = self
            .command_slots
            .try_acquire()
            .map_err(|_| invalid("Too many pending plugin requests"))?;
        let available = self.connection_providers("en")?;
        let lookup = |kind: &str, id: &str| {
            let mut matching = available
                .iter()
                .filter(|item| item.kind == kind && item.provider_id == id);
            let item = matching
                .next()
                .ok_or_else(|| invalid("Plugin provider unavailable"))?;
            if matching.next().is_some() {
                return Err(invalid("Ambiguous provider identity"));
            }
            Ok(item)
        };
        let item = lookup("connection", &config.provider_id)?;
        let connection = self.provider_session(item, "connection")?;
        let mut credential = config
            .credential_id
            .as_ref()
            .map(|id| json!({"kind":"credential","id":id}));
        if let Some(id) = &config.authentication_provider_id {
            let auth = lookup("authentication", id)?;
            let session = self.provider_session(auth, "authentication")?;
            let revoked = connection.stopped();
            let mut payload = json!({"connectionProviderId":config.provider_id,"configuration":config.configuration});
            if let Some(value) = credential.take() {
                payload["credential"] = value
            }
            credential = tokio::select! {
                biased;
                _=revoked.cancelled()=>return Err(TransportError::Cancelled),
                answer=authenticate(session,payload,auth.plugin_id==item.plugin_id,stop)=>answer?,
            };
        }
        Ok((connection, credential))
    }
}

struct Exchange {
    session: Session,
    id: String,
    finished: bool,
}
impl Drop for Exchange {
    fn drop(&mut self) {
        self.session.leases().revoke_operation(&self.id);
        if self.finished || self.session.stopped().is_cancelled() {
            return;
        }
        let session = self.session.clone();
        let payload = json!({"operationId":self.id});
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                let fresh = CancellationToken::new();
                let _ = tokio::time::timeout(
                    Duration::from_secs(1),
                    session.invoke_control("cancel", payload, &fresh),
                )
                .await;
            });
        }
    }
}

async fn authenticate(
    session: Session,
    mut payload: Value,
    same_owner: bool,
    stop: &CancellationToken,
) -> Result<Option<Value>, TransportError> {
    let id = format!("authentication:{}", uuid::Uuid::new_v4());
    payload["operationId"] = json!(id);
    if payload.to_string().len() > 128 * 1024 {
        return Err(invalid("Authentication settings too large"));
    }
    let mut exchange = Exchange {
        session,
        id,
        finished: false,
    };
    let mut result = exchange
        .session
        .invoke("begin", payload, None, stop)
        .await?;
    for index in 0..=32 {
        if !AUTH.is_valid(&result) {
            return Err(invalid("Invalid authentication response"));
        }
        match result["status"].as_str() {
            Some("authenticated") => {
                let reference = result.get("credential").cloned();
                if !same_owner && reference.as_ref().is_some_and(|v| v["kind"] == "secret") {
                    return Err(invalid(
                        "Cross-plugin authentication requires a host credential",
                    ));
                }
                exchange.finished = true;
                return Ok(reference);
            }
            Some("challenge") if index < 32 => {
                let challenge = &result["challenge"];
                let response = answer(&exchange.session, challenge, stop).await?;
                let mut payload = json!({"operationId":exchange.id,"challengeId":challenge["id"]});
                if matches!(challenge["kind"].as_str(), Some("password" | "otp")) {
                    let Value::String(value) = response else {
                        return Err(invalid("Invalid authentication response"));
                    };
                    payload["response"] = exchange
                        .session
                        .leases()
                        .issue(&exchange.id, Zeroizing::new(value), 30000)
                        .map_err(invalid)?;
                } else {
                    payload["response"] = response
                }
                result = exchange
                    .session
                    .invoke_control("respond", payload, stop)
                    .await?;
                exchange.session.leases().revoke_operation(&exchange.id);
            }
            Some("challenge") => return Err(invalid("Too many authentication challenges")),
            _ => {
                exchange.finished = true;
                return Err(if result["status"] == "cancelled" {
                    TransportError::Cancelled
                } else {
                    invalid("Plugin authentication failed")
                });
            }
        }
    }
    Err(invalid("Authentication incomplete"))
}

async fn answer(
    session: &Session,
    c: &Value,
    stop: &CancellationToken,
) -> Result<Value, TransportError> {
    let title = &c["title"];
    let result = match c["kind"].as_str() {
        Some("text" | "password" | "otp") => {
            let v = session
                .challenge("ui.input", json!([title, null, c]), stop)
                .await?;
            if !v
                .as_str()
                .is_some_and(|s| (1..=8192).contains(&s.chars().count()))
            {
                return Err(TransportError::Cancelled);
            }
            return Ok(v);
        }
        Some("choice") => {
            let v = session
                .challenge("ui.quickPick", json!([title, c["choices"], c]), stop)
                .await?;
            let valid = |id: &Value| {
                c["choices"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|choice| choice["id"] == *id)
            };
            if c["multiple"] == true {
                let mut seen = HashSet::new();
                if v.as_array().is_some_and(|a| {
                    !a.is_empty() && a.len() <= 64 && a.iter().all(|k| valid(k) && seen.insert(k))
                }) {
                    return Ok(v);
                }
            } else if valid(&v) {
                return Ok(v);
            }
            return Err(invalid("Invalid authentication selection"));
        }
        Some("browser") => {
            session
                .challenge(
                    "ui.openExternalUrl",
                    json!([{"title":title,"url":c["url"]},null,c]),
                    stop,
                )
                .await?
        }
        Some("deviceCode") => {
            let expires = c["expiresAt"].as_i64().unwrap_or(0);
            let remaining = expires.saturating_sub(audit_log::unix_millis_now());
            if remaining <= 0 {
                return Err(TransportError::Cancelled);
            }
            let result = tokio::time::timeout(
                Duration::from_millis(remaining as u64),
                session.challenge(
                    "ui.openExternalUrl",
                    json!([{"title":title,"url":c["verificationUri"]},null,c]),
                    stop,
                ),
            )
            .await
            .map_err(|_| TransportError::Cancelled)??;
            if audit_log::unix_millis_now() >= expires {
                return Err(TransportError::Cancelled);
            }
            result
        }
        Some("confirmation") => session.challenge("ui.confirm", json!([c]), stop).await?,
        _ => return Err(invalid("Unknown authentication challenge")),
    };
    if !result.is_boolean() {
        return Err(invalid("Expected authentication confirmation"));
    }
    Ok(result)
}
