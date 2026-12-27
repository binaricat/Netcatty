//! A sync transaction pins the existing plugin worker and serializes operations
//! using the same provider. Only opaque credential references cross the wire.
use super::*;
use qjs::provider::{Session, Streams};
use std::sync::{LazyLock, Weak};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

mod transfer;
use transfer::{Transfer, INLINE_BYTES, MAX_BYTES, WINDOW_BYTES};
#[cfg(test)]
mod tests;

type Outcome<T> = Result<T, TransportError>;

pub struct PluginSyncObject {
    pub bytes: Vec<u8>,
    pub revision: Option<String>,
    pub content_type: Option<String>,
}

// Keep a registration while waiting too. Drop the guard before the registration
// so cancellation of the last waiter removes the weak entry immediately.
struct Registration {
    host: Weak<DefaultPluginHostService>,
    key: (String, String),
    guard: Option<OwnedMutexGuard<()>>,
}
impl Drop for Registration {
    fn drop(&mut self) {
        drop(self.guard.take());
        if let Some(host) = self.host.upgrade() {
            let mut sessions = host.sync_sessions.lock();
            if sessions
                .get(&self.key)
                .is_some_and(|lock| lock.strong_count() == 0)
            {
                sessions.remove(&self.key);
            }
        }
    }
}

pub struct PluginSyncSession {
    session: Session,
    item: HostProvider,
    invalidated: CancellationToken,
    registration: Registration,
}

impl DefaultPluginHostService {
    pub async fn sync_session(self: &Arc<Self>, item: &HostProvider) -> Outcome<PluginSyncSession> {
        let invalidated = self
            .importer_invalidation(item)
            .ok_or(TransportError::Cancelled)?;
        let key = (item.plugin_id.clone(), item.provider_id.clone());
        let lock = {
            let mut sessions = self.sync_sessions.lock();
            sessions
                .get(&key)
                .and_then(Weak::upgrade)
                .unwrap_or_else(|| {
                    let lock = Arc::new(AsyncMutex::new(()));
                    sessions.insert(key.clone(), Arc::downgrade(&lock));
                    lock
                })
        };
        let mut registration = Registration {
            host: Arc::downgrade(self),
            key,
            guard: None,
        };
        registration.guard = Some(tokio::select! {
            biased;
            _ = invalidated.cancelled() => return Err(TransportError::Cancelled),
            guard = lock.lock_owned() => guard,
        });
        let host = self.clone();
        let item = item.clone();
        tokio::task::spawn_blocking(move || {
            let session = host.provider_session(&item, "sync")?;
            Ok(PluginSyncSession {
                session,
                item,
                invalidated,
                registration,
            })
        })
        .await
        .map_err(|_| invalid("Sync provider unavailable"))?
    }
}

struct Operation<'a> {
    id: String,
    leases: &'a CredentialLeases,
}
impl Drop for Operation<'_> {
    fn drop(&mut self) {
        self.leases.revoke_operation(&self.id);
    }
}

// Compile only the public contract definitions actually used in this process.
fn validators(
    method: &str,
) -> Outcome<(
    &'static jsonschema::Validator,
    &'static jsonschema::Validator,
)> {
    macro_rules! pair {
        ($request:literal,$reply:literal) => {{
            static REQUEST: LazyLock<jsonschema::Validator> =
                LazyLock::new(|| package::validator($request));
            static REPLY: LazyLock<jsonschema::Validator> =
                LazyLock::new(|| package::validator($reply));
            (&*REQUEST, &*REPLY)
        }};
    }
    Ok(match method {
        "connect" => pair!("SyncConnectPayload", "SyncConnectResult"),
        "disconnect" => pair!("SyncDisconnectPayload", "SyncDisconnectResult"),
        "getAccount" => pair!("SyncGetAccountPayload", "SyncGetAccountResult"),
        "getCapabilities" => pair!("SyncGetCapabilitiesPayload", "SyncCapabilitiesResult"),
        "readObject" => pair!("SyncReadObjectPayload", "SyncReadObjectResult"),
        "writeObject" => pair!("SyncWriteObjectPayload", "SyncWriteObjectResult"),
        "deleteObject" => pair!("SyncDeleteObjectPayload", "SyncDeleteObjectResult"),
        _ => return Err(invalid("Unknown sync provider method")),
    })
}

fn contains_nul(value: &Value) -> bool {
    value.as_str().is_some_and(|s| s.contains('\0'))
}

impl PluginSyncSession {
    pub const MAX_OBJECT_BYTES: usize = MAX_BYTES;

    async fn invoke(
        &self,
        method: &str,
        mut payload: Value,
        stream: Option<Arc<Mutex<dyn Streams>>>,
        stop: &CancellationToken,
    ) -> Outcome<Value> {
        if stop.is_cancelled() || self.invalidated.is_cancelled() {
            return Err(TransportError::Cancelled);
        }
        let host = self
            .registration
            .host
            .upgrade()
            .ok_or(TransportError::Cancelled)?;
        let _permit = host
            .command_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| invalid("Too many pending plugin requests"))?;
        let action = match method {
            "readObject" => "read",
            "writeObject" => "write",
            "deleteObject" => "delete",
            _ => method,
        };
        let operation = Operation {
            id: format!("sync:{action}:{}", uuid::Uuid::new_v4()),
            leases: self.session.leases(),
        };
        payload["operationId"] = json!(operation.id);
        if stream.is_some() {
            payload["windowBytes"] = json!(WINDOW_BYTES);
            if method == "readObject" {
                payload["outputStreamId"] = json!(format!("{}:output", operation.id));
            } else {
                payload["inputStreamId"] = json!(format!("{}:input", operation.id));
            }
        }
        let (request, reply) = validators(method)?;
        if payload.to_string().len() > 128 * 1024
            || !request.is_valid(&payload)
            || contains_nul(&payload["key"])
            || contains_nul(&payload["expectedRevision"])
        {
            return Err(invalid("Invalid sync provider request"));
        }
        let call = async {
            if let Some(reference) = payload.get("credential").cloned() {
                let item = self.item.clone();
                let credential = Arc::new(
                    tokio::task::spawn_blocking(move || {
                        host.validate_sync_credential(&item, &reference)
                    })
                    .await
                    .map_err(|_| invalid("Sync credential unavailable"))??,
                );
                self.session.connect_sync(payload, &credential, stop).await
            } else {
                self.session.invoke(method, payload, stream, stop).await
            }
        };
        let result = tokio::select! {
            biased;
            _ = stop.cancelled() => return Err(TransportError::Cancelled),
            _ = self.invalidated.cancelled() => return Err(TransportError::Cancelled),
            result = call => result?,
        };
        if !reply.is_valid(&result)
            || contains_nul(&result["revision"])
            || contains_nul(&result["account"]["id"])
        {
            return Err(invalid("Invalid sync provider reply"));
        }
        Ok(result)
    }

    pub async fn connect(
        &self,
        configuration: Value,
        credential: Option<Value>,
        stop: &CancellationToken,
    ) -> Outcome<Value> {
        let mut payload = json!({});
        payload["configuration"] = configuration;
        if let Some(reference) = credential {
            payload["credential"] = reference;
        }
        Ok(self.invoke("connect", payload, None, stop).await?["account"].take())
    }

    pub async fn disconnect(&self, stop: &CancellationToken) -> Outcome<()> {
        self.invoke("disconnect", json!({}), None, stop).await?;
        Ok(())
    }

    pub async fn get_account(&self, stop: &CancellationToken) -> Outcome<Option<Value>> {
        let account = self.invoke("getAccount", json!({}), None, stop).await?["account"].take();
        Ok((!account.is_null()).then_some(account))
    }

    pub async fn get_capabilities(&self, stop: &CancellationToken) -> Outcome<Value> {
        self.invoke("getCapabilities", json!({}), None, stop).await
    }

    /// Like Electron, offer an output stream even when the provider may
    /// choose to return an inline object or a not-found result.
    pub async fn read_object(
        &self,
        key: &str,
        _prefer_stream: bool,
        stop: &CancellationToken,
    ) -> Outcome<Option<PluginSyncObject>> {
        let output = Arc::new(Mutex::new(Transfer::output()));
        let result = self
            .invoke("readObject", json!({"key":key}), Some(output.clone()), stop)
            .await?;
        let object = output.lock().finish_read(result)?;
        Ok(object)
    }

    /// None means unconditional, Some(None) means create-only.
    pub async fn write_object(
        &self,
        key: &str,
        bytes: Vec<u8>,
        expected_revision: Option<Option<&str>>,
        prefer_stream: bool,
        stop: &CancellationToken,
    ) -> Outcome<Value> {
        if bytes.len() > MAX_BYTES {
            return Err(invalid("Sync object too large"));
        }
        let mut payload = json!({"key":key, "byteLength":bytes.len()});
        if let Some(expected) = expected_revision {
            payload["expectedRevision"] = json!(expected);
        }
        if prefer_stream || bytes.len() > INLINE_BYTES {
            let input = Arc::new(Mutex::new(Transfer::input(bytes)));
            let result = self
                .invoke("writeObject", payload, Some(input.clone()), stop)
                .await?;
            input.lock().finish_write()?;
            Ok(result)
        } else {
            payload["encoding"] = json!("base64");
            payload["data"] = Value::String(STANDARD.encode(bytes));
            self.invoke("writeObject", payload, None, stop).await
        }
    }

    pub async fn delete_object(
        &self,
        key: &str,
        expected_revision: Option<&str>,
        stop: &CancellationToken,
    ) -> Outcome<bool> {
        let mut payload = json!({"key":key});
        if let Some(expected) = expected_revision {
            payload["expectedRevision"] = json!(expected);
        }
        Ok(self.invoke("deleteObject", payload, None, stop).await?["deleted"] == true)
    }
}
