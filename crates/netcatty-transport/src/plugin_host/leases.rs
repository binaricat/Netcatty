//! One registry per worker. These handles are never persisted. A guest's echoed
//! operation ID cannot choose the origin used to redeem a network credential.
use super::*;
use parking_lot::Mutex;
use std::time::Instant;
use zeroize::Zeroizing;

pub(super) type Secret = Zeroizing<String>;
type Outcome<T> = Result<T, &'static str>;
type Retrieval = Pin<Box<dyn Future<Output = Outcome<Secret>> + Send>>;
struct Entry {
    operation: String,
    expires: i64,
    deadline: Instant,
    resolve: Box<dyn FnOnce(CredentialLeases) -> Retrieval + Send>,
}
#[derive(Clone)]
pub struct CredentialLeases {
    stop: CancellationToken,
    entries: Arc<Mutex<HashMap<String, Entry>>>,
}
const INVALID: &str = "Credential unavailable";
impl CredentialLeases {
    pub(super) fn new(stop: CancellationToken) -> Self {
        Self {
            stop,
            entries: Default::default(),
        }
    }
    pub(super) fn issue(&self, operation: &str, secret: Secret, ttl_ms: u64) -> Outcome<Value> {
        self.defer(operation, ttl_ms, move |_| async move { Ok(secret) })
    }
    pub(super) fn defer<F: Future<Output = Outcome<Secret>> + Send + 'static>(
        &self,
        operation: &str,
        ttl_ms: u64,
        resolve: impl FnOnce(CredentialLeases) -> F + Send + 'static,
    ) -> Outcome<Value> {
        if self.stop.is_cancelled()
            || !valid_operation(operation)
            || !(1..=60_000).contains(&ttl_ms)
        {
            return Err(INVALID);
        }
        let mut entries = self.entries.lock();
        let now = Instant::now();
        entries.retain(|_, e| e.deadline > now);
        if entries.len() >= 128 {
            return Err("Too many outstanding credential leases");
        }
        let id = uuid::Uuid::new_v4().simple().to_string();
        let expires = audit_log::unix_millis_now() + ttl_ms as i64;
        entries.insert(
            id.clone(),
            Entry {
                operation: operation.into(),
                expires,
                deadline: now + Duration::from_millis(ttl_ms),
                resolve: Box::new(move |store| Box::pin(resolve(store))),
            },
        );
        Ok(json!({"kind":"secret-lease","id":id,"operationId":operation,"expiresAt":expires}))
    }
    pub(super) fn revoke_operation(&self, operation: &str) {
        self.entries
            .lock()
            .retain(|_, entry| entry.operation != operation);
    }
    pub(super) fn clear(&self) {
        self.entries.lock().clear()
    }
    pub(super) async fn consume(&self, lease: &Value, operation: &str) -> Outcome<Secret> {
        let id = lease["id"].as_str().ok_or(INVALID)?;
        let entry = {
            let mut entries = self.entries.lock();
            if self.stop.is_cancelled() {
                entries.clear();
                return Err(INVALID);
            }
            let entry = entries.get(id).ok_or(INVALID)?;
            if entry.deadline <= Instant::now() || entry.expires <= audit_log::unix_millis_now() {
                entries.remove(id);
                return Err(INVALID);
            }
            if entry.operation != operation
                || lease["operationId"] != operation
                || lease["expiresAt"] != entry.expires
                || lease["kind"] != "secret-lease"
            {
                return Err(INVALID);
            }
            entries.remove(id).ok_or(INVALID)?
        };
        tokio::select! {
            biased;
            _=self.stop.cancelled()=>Err(INVALID),
            _=tokio::time::sleep_until(entry.deadline.into())=>Err(INVALID),
            value=(entry.resolve)(self.clone())=>value.and_then(|s|if s.is_empty() || s.len()>65536 || self.stop.is_cancelled(){Err(INVALID)}else{Ok(s)}),
        }
    }
}

fn valid_operation(s: &str) -> bool {
    (1..=128).contains(&s.encode_utf16().count()) && !s.chars().any(char::is_control)
}

pub(super) fn validate(args: &mut Value) -> Outcome<(&'static str, String)> {
    if !args.as_array().is_some_and(|a| a.len() == 2) {
        return Err(INVALID);
    }
    // Only bounded fields may travel to an approval prompt or live in a deferred lookup.
    let reference = args[0].as_object_mut().ok_or(INVALID)?;
    let secret = reference.get("kind").and_then(Value::as_str) == Some("secret");
    reference.retain(|k, _| matches!(k.as_str(), "kind" | "id") || (secret && k == "key"));
    args[1]
        .as_object_mut()
        .ok_or(INVALID)?
        .retain(|k, _| matches!(k.as_str(), "operationId" | "purpose" | "ttlMs"));
    let reference = &args[0];
    let opts = &args[1];
    if !opts["operationId"].as_str().is_some_and(valid_operation)
        || !opts["purpose"].as_str().is_some_and(|s| {
            (1..=256).contains(&s.encode_utf16().count()) && !s.chars().any(char::is_control)
        })
        || opts
            .get("ttlMs")
            .is_some_and(|t| !t.as_u64().is_some_and(|n| (1..=60000).contains(&n)))
        || !reference["id"].as_str().is_some_and(|s| {
            (16..=256).contains(&s.encode_utf16().count()) && !s.chars().any(char::is_control)
        })
    {
        return Err(INVALID);
    }
    match reference["kind"].as_str() {
        Some("credential") => Ok((
            "vault.credentials",
            format!("credential:{}", reference["id"].as_str().unwrap()),
        )),
        Some("secret") => {
            let key = reference["key"]
                .as_str()
                .filter(|k| {
                    (1..=256).contains(&k.encode_utf16().count())
                        && !k.chars().any(char::is_control)
                })
                .ok_or(INVALID)?;
            Ok(("secrets", format!("secret:{key}")))
        }
        _ => Err(INVALID),
    }
}
