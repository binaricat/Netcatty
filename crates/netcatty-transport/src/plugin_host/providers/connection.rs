//! A terminal holds a capability for one activated provider, never a lookup by
//! name. Closing it interrupts both directions, even when the consumer is idle.
use crate::plugin_host::{
    package::{invalid, validator},
    qjs::provider::Session,
    DefaultPluginHostService,
};
use crate::traits::TerminalTransport;
use crate::types::{
    ConnectionProgressEvent, ConnectionStage, ExecOutput, SessionStatus, TransportError,
    TransportEvent,
};
use async_channel::{Receiver, Sender};
use async_trait::async_trait;
use bytes::Bytes;
use netcatty_domain::{
    models::PluginConnectionConfig, plugin_connection, session_exit::SessionExit,
};
use parking_lot::Mutex;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::{Arc, LazyLock, Weak};
use std::time::Duration;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

#[cfg(test)]
mod tests;

const CHUNK: usize = 64 * 1024;
const SLOTS: usize = 4;
const WINDOW: usize = CHUNK * SLOTS;
const POLL: Duration = Duration::from_millis(500);

static OPEN: LazyLock<jsonschema::Validator> = LazyLock::new(|| validator("ConnectionOpenPayload"));
static OPENED: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("ConnectionOpenResult"));
static STATUS: LazyLock<jsonschema::Validator> =
    LazyLock::new(|| validator("ConnectionStatusResult"));

struct Reservation {
    ids: Arc<Mutex<HashSet<String>>>,
    id: String,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.ids.lock().remove(&self.id);
    }
}

struct Endpoint {
    provider: Session,
    id: String,
    input: Sender<Bytes>,
    writes: tokio::sync::Mutex<()>,
}

struct Terminal {
    id: String,
    endpoint: Weak<Endpoint>,
    events: Receiver<TransportEvent>,
    stop: CancellationToken,
    finished: watch::Receiver<Option<Result<(), String>>>,
}

impl DefaultPluginHostService {
    pub async fn connect_terminal(
        self: &Arc<Self>,
        session_id: String,
        config: PluginConnectionConfig,
        columns: u16,
        rows: u16,
        stop: CancellationToken,
    ) -> Result<Arc<dyn TerminalTransport>, TransportError> {
        if stop.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        dimensions(columns, rows)?;
        if session_id.is_empty() || session_id.chars().count() > 128 || session_id.contains('\0') {
            return Err(invalid("Invalid plugin session ID"));
        }
        let auth = config.authentication_provider_id.is_some();
        let credential = config.credential_id.is_some();
        let config = plugin_connection::sanitize(&format!("plugin:{}", config.provider_id), config)
            .filter(|c| {
                c.authentication_provider_id.is_some() == auth
                    && c.credential_id.is_some() == credential
            })
            .ok_or_else(|| invalid("Invalid plugin connection configuration"))?;
        if !self.connection_ids.lock().insert(session_id.clone()) {
            return Err(invalid("Duplicate plugin session ID"));
        }
        let reservation = Reservation {
            ids: self.connection_ids.clone(),
            id: session_id.clone(),
        };
        let (provider, credential) = self.connection_session(&config, &stop).await?;
        // Bound outstanding authorization prompts, not live terminals.
        let _opening = self
            .command_slots
            .try_acquire()
            .map_err(|_| invalid("Too many pending plugin requests"))?;
        let op = format!("connection:{}", uuid::Uuid::new_v4());
        let mut payload = json!({
            "operationId":op,"configuration":config.configuration,
            "inputStreamId":format!("{op}:input"),"outputStreamId":format!("{op}:output"),
            "columns":columns,"rows":rows,"windowBytes":WINDOW
        });
        if let Some(auth) = config.authentication_provider_id {
            payload["authenticationProviderId"] = Value::String(auth);
        }
        if let Some(credential) = credential {
            payload["credential"] = credential;
        }
        if !OPEN.is_valid(&payload) || payload.to_string().len() > 128 * 1024 {
            return Err(invalid("Invalid plugin connection request"));
        }

        // Dropping the open future must also invalidate streams already handed
        // to a provider that remains alive for other sessions.
        let stop = stop.child_token();
        // An explicit close first notifies the provider while its stream
        // handles are still valid. The guard also covers abandoned opens.
        let stream = CancellationToken::new();
        let cleanup = stream.clone().drop_guard();
        let revoked = provider.stopped();
        let (input, reader) = async_channel::bounded(SLOTS);
        let (writer, output) = async_channel::bounded(SLOTS);
        let (tx, events) = async_channel::bounded(SLOTS);
        let mut startup = Vec::new();
        let result = {
            let opening = provider.open_duplex(payload, reader, writer, &stream);
            tokio::pin!(opening);
            loop {
                tokio::select! {
                    biased;
                    _ = stop.cancelled() => return Err(TransportError::Cancelled),
                    _ = revoked.cancelled() => return Err(TransportError::Cancelled),
                    _ = stream.cancelled() => return Err(TransportError::Cancelled),
                    reply = &mut opening => break reply?,
                    data = output.recv() => {
                        let bytes = data.map_err(|_| invalid("Connection ended during startup"))?;
                        if bytes.len() > WINDOW - startup.len() {
                            return Err(invalid("Plugin exceeded initial output window"));
                        }
                        startup.extend_from_slice(&bytes);
                    }
                }
            }
        };
        if output.is_closed()
            || stream.is_cancelled()
            || revoked.is_cancelled()
            || stop.is_cancelled()
        {
            return Err(invalid("Connection ended during startup"));
        }
        if !OPENED.is_valid(&result) {
            return Err(invalid("Invalid plugin connection response"));
        }
        let id = result["connectionId"]
            .as_str()
            .filter(|id| !id.contains('\0'))
            .ok_or_else(|| invalid("Invalid provider connection ID"))?;
        let initial = if result["status"] == "connected" {
            SessionStatus::Connected
        } else {
            SessionStatus::Connecting
        };
        let opening_logs: Vec<_> = diagnostics(&result).collect();
        let endpoint = Arc::new(Endpoint {
            provider,
            id: id.to_owned(),
            input,
            writes: Default::default(),
        });
        let (done, finished) = watch::channel(None);
        let terminal = Arc::new(Terminal {
            id: session_id,
            endpoint: Arc::downgrade(&endpoint),
            events,
            stop: stop.clone(),
            finished,
        });
        tokio::spawn(async move {
            // The two futures share only the event queue. A slow status reply
            // must not block shell output or an out-of-band interrupt.
            let pump = async {
                for line in opening_logs {
                    let mut progress = ConnectionProgressEvent::new(
                        1,
                        1,
                        "Plugin",
                        "",
                        ConnectionStage::Connecting,
                        None,
                    );
                    progress.log_line = line;
                    tx.send(TransportEvent::ConnectionProgress(progress))
                        .await
                        .map_err(|_| TransportError::Cancelled)?;
                }
                tx.send(TransportEvent::Status(initial))
                    .await
                    .map_err(|_| TransportError::Cancelled)?;
                if !startup.is_empty() {
                    tx.send(TransportEvent::Output(Bytes::from(startup)))
                        .await
                        .map_err(|_| TransportError::Cancelled)?;
                }
                while let Ok(bytes) = output.recv().await {
                    tx.send(TransportEvent::Output(bytes))
                        .await
                        .map_err(|_| TransportError::Cancelled)?;
                }
                Ok(SessionExit::Exited(Some(0)))
            };
            let end = tokio::select! {
                biased;
                _ = stop.cancelled() => None,
                _ = revoked.cancelled() => Some(Err(TransportError::Cancelled)),
                _ = stream.cancelled() => Some(Err(invalid("Plugin connection stream failed"))),
                exit = pump => Some(exit),
                exit = endpoint.monitor(&tx, initial, &stream) => Some(exit),
            };
            let local = end.is_none();
            // Unblock pending reads with EOF and reject new writes immediately.
            // Keep the stream handle alive until the provider acknowledges
            // close. A pending output.write can still resume and call read().
            endpoint.input.close();
            output.close();
            let closed = if !revoked.is_cancelled() && (local || matches!(end, Some(Err(_)))) {
                tokio::time::timeout(
                    Duration::from_secs(5),
                    endpoint.control("close", json!({}), &revoked),
                )
                .await
                .map_err(|_| "Plugin close timed out".to_owned())
                .and_then(|r| r.map(|_| ()).map_err(|e| e.to_string()))
            } else {
                Ok(())
            };
            drop(cleanup);
            drop(endpoint);
            drop(reservation);
            let _ = done.send(Some(closed));
            // EOF may arrive before a signal handler's acknowledgement.
            // Leave its bounded reply alive after publishing the exit.
            if let Some(exit) = end {
                let final_events = async {
                    let reason = match exit {
                        Ok(exit) => exit,
                        Err(err) => {
                            let _ = tx.send(TransportEvent::Error(err.to_string())).await;
                            SessionExit::Unexpected
                        }
                    };
                    let _ = tx.send(TransportEvent::Exited(reason)).await;
                };
                tokio::select! {
                    _ = stop.cancelled() => (),
                    _ = final_events => (),
                }
            }
        });
        Ok(terminal)
    }
}

fn diagnostic_text(message: &str) -> String {
    message.chars().filter(|c| !c.is_control()).collect()
}

fn diagnostics(reply: &Value) -> impl Iterator<Item = String> + '_ {
    reply["diagnostics"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|issue| {
            Some(format!(
                "[Plugin {}] {}",
                issue["severity"].as_str()?,
                diagnostic_text(issue["message"].as_str()?)
            ))
        })
}

fn dimensions(cols: u16, rows: u16) -> Result<(), TransportError> {
    if !(1..=16_384).contains(&cols) || !(1..=16_384).contains(&rows) {
        return Err(invalid("Invalid plugin terminal dimensions"));
    }
    Ok(())
}

impl Endpoint {
    async fn control(
        &self,
        operation: &str,
        mut payload: Value,
        stop: &CancellationToken,
    ) -> Result<Value, TransportError> {
        payload["connectionId"] = Value::String(self.id.clone());
        payload["operationId"] =
            Value::String(format!("connection:{operation}:{}", uuid::Uuid::new_v4()));
        let reply = self
            .provider
            .invoke_control(operation, payload, stop)
            .await?;
        if operation == "getStatus" {
            if !STATUS.is_valid(&reply) {
                return Err(invalid("Invalid plugin connection status"));
            }
        } else if !reply.is_null() {
            return Err(invalid("Invalid plugin control acknowledgement"));
        }
        Ok(reply)
    }

    async fn monitor(
        &self,
        tx: &Sender<TransportEvent>,
        mut last: SessionStatus,
        stop: &CancellationToken,
    ) -> Result<SessionExit, TransportError> {
        let mut retried = false;
        loop {
            tokio::time::sleep(POLL).await;
            let reply = self.control("getStatus", json!({}), stop).await?;
            let status = match reply["status"].as_str() {
                Some("connected") => {
                    retried = false;
                    SessionStatus::Connected
                }
                Some("connecting") => SessionStatus::Connecting,
                Some("reconnecting") => SessionStatus::Reconnecting,
                Some("closed" | "error") if reply["retryable"] == true && !retried => {
                    retried = true;
                    self.control("reconnect", json!({}), stop).await?;
                    SessionStatus::Reconnecting
                }
                _ => {
                    let lines: Vec<_> = reply["message"]
                        .as_str()
                        .filter(|m| !m.is_empty())
                        .map(diagnostic_text)
                        .into_iter()
                        .chain(diagnostics(&reply))
                        .collect();
                    if lines.is_empty() && reply["status"] == "closed" {
                        return Ok(SessionExit::RemoteClosedWithoutStatus);
                    }
                    return Err(TransportError::Connect(if lines.is_empty() {
                        "Plugin connection failed".into()
                    } else {
                        lines.join("\r\n")
                    }));
                }
            };
            if status != last {
                tx.send(TransportEvent::Status(status))
                    .await
                    .map_err(|_| TransportError::Cancelled)?;
                last = status;
            }
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Terminal {
    fn endpoint(&self) -> Result<Arc<Endpoint>, TransportError> {
        self.endpoint
            .upgrade()
            .filter(|e| !self.stop.is_cancelled() && !e.input.is_closed())
            .ok_or(TransportError::Cancelled)
    }
}

#[async_trait]
impl TerminalTransport for Terminal {
    fn session_id(&self) -> &str {
        &self.id
    }

    fn events(&self) -> Receiver<TransportEvent> {
        self.events.clone()
    }

    async fn write(&self, data: Bytes) -> Result<(), TransportError> {
        let endpoint = self.endpoint()?;
        let write = async {
            let _lock = endpoint.writes.lock().await;
            if data.is_empty() {
                return endpoint
                    .input
                    .send(data)
                    .await
                    .map_err(|_| TransportError::Cancelled);
            }
            for chunk in data.chunks(CHUNK) {
                // Never pin an entire paste in the queue with a small slice.
                endpoint
                    .input
                    .send(Bytes::copy_from_slice(chunk))
                    .await
                    .map_err(|_| TransportError::Cancelled)?;
            }
            Ok(())
        };
        let revoked = endpoint.provider.stopped();
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Err(TransportError::Cancelled),
            _ = revoked.cancelled() => Err(TransportError::Cancelled),
            result = write => result,
        }
    }

    async fn resize(&self, columns: u16, rows: u16) -> Result<(), TransportError> {
        dimensions(columns, rows)?;
        self.endpoint()?
            .control("resize", json!({"columns":columns,"rows":rows}), &self.stop)
            .await?;
        Ok(())
    }

    async fn interrupt(&self) -> Result<(), TransportError> {
        self.endpoint()?
            .control("signal", json!({"signal":"interrupt"}), &self.stop)
            .await?;
        Ok(())
    }

    async fn exec_one_shot(&self, _: &str) -> Result<ExecOutput, TransportError> {
        Err(TransportError::Unsupported(
            "Plugin terminal has no auxiliary exec channel".into(),
        ))
    }

    async fn close(&self) -> Result<(), TransportError> {
        self.stop.cancel();
        let mut finished = self.finished.clone();
        let outcome = finished
            .wait_for(Option::is_some)
            .await
            .map_err(|_| TransportError::Cancelled)?;
        outcome
            .clone()
            .unwrap_or(Ok(()))
            .map_err(TransportError::Protocol)
    }
}
