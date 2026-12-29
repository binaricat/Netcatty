use std::collections::HashMap;
use std::path::{Path, PathBuf};
mod persistence;
use persistence::Backing;
use std::sync::{Arc, OnceLock};

use parking_lot::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CertProtocol {
    Rdp,
    Vnc,
}

impl CertProtocol {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Rdp => "rdp",
            Self::Vnc => "vnc",
        }
    }

    pub const fn default_port(self) -> u16 {
        match self {
            Self::Rdp => 3389,
            Self::Vnc => 5900,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownRemoteDesktopCertRecord {
    pub fingerprint_sha256: String,
    pub subject: Option<String>,
    pub issuer: Option<String>,
    pub valid_from: Option<String>,
    pub valid_to: Option<String>,
    pub trusted_at: u64,
    pub last_seen_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownRemoteDesktopCertEntry {
    pub key: String,
    pub protocol: CertProtocol,
    pub host: String,
    pub port: u16,
    pub record: KnownRemoteDesktopCertRecord,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteDesktopCertVerificationResult {
    Trusted { previous_fingerprint: String },
    FirstSeen,
    Changed { previous_fingerprint: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteDesktopCertDecisionValue {
    Reject,
    AcceptOnce,
    AcceptAlways,
}

/// Accept a full SHA-256 digest, either compact or separated into octets.
/// Never turn malformed stored text into a trusted pin by stripping arbitrary bytes.
pub fn normalize_cert_fingerprint(fingerprint: &str) -> String {
    let trimmed = fingerprint.trim();
    let lower = trimmed.to_ascii_lowercase();
    let stripped = if lower.starts_with("sha-256:") {
        &trimmed[8..]
    } else if lower.starts_with("sha256:") {
        &trimmed[7..]
    } else {
        trimmed
    };
    let digest = stripped.trim();
    let stride = match digest.len() {
        64 => 2,
        95 if matches!(digest.as_bytes()[2], b':' | b' ' | b'-') => 3,
        _ => return String::new(),
    };
    if !digest.bytes().enumerate().all(|(i, b)| {
        if i % stride == 2 {
            b == digest.as_bytes()[2]
        } else {
            b.is_ascii_hexdigit()
        }
    }) {
        return String::new();
    }
    let mut out = String::with_capacity(95);
    for octet in digest.as_bytes().chunks(stride) {
        if !out.is_empty() {
            out.push(':');
        }
        out.push(octet[0].to_ascii_uppercase() as char);
        out.push(octet[1].to_ascii_uppercase() as char);
    }
    out
}

pub fn get_remote_desktop_cert_key(protocol: CertProtocol, host: &str, port: u16) -> String {
    let normalized_host = host.trim().to_ascii_lowercase();
    let normalized_port = if port > 0 {
        port
    } else {
        protocol.default_port()
    };
    format!("{}:{normalized_host}:{normalized_port}", protocol.as_str())
}

/// Parse `protocol:host:port` safely including IPv6 literals (`rdp:::1:3389`, `rdp:[fe80::1]:3389`).
pub fn parse_remote_desktop_cert_key(key: &str) -> Option<(CertProtocol, String, u16)> {
    let first_colon = key.find(':')?;
    let last_colon = key.rfind(':')?;
    if first_colon == 0 || last_colon <= first_colon + 1 || last_colon >= key.len() - 1 {
        return None;
    }
    let protocol = match key[..first_colon].to_ascii_lowercase().as_str() {
        "rdp" => CertProtocol::Rdp,
        "vnc" => CertProtocol::Vnc,
        _ => return None,
    };
    let host = key[first_colon + 1..last_colon].trim();
    if host.is_empty() {
        return None;
    }
    let port_str = &key[last_colon + 1..];
    if port_str.is_empty() || port_str.len() > 5 || !port_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let port: u16 = port_str.parse().ok()?;
    if port == 0 {
        return None;
    }
    Some((protocol, host.to_string(), port))
}

/// Persistent TOFU certificate store (`knownRemoteDesktopCerts.ts`).
pub struct KnownRemoteDesktopCertStore {
    backing: Backing,
    pub(crate) revision: uuid::Uuid,
    records: HashMap<String, KnownRemoteDesktopCertRecord>,
    listeners: Vec<Arc<dyn Fn() + Send + Sync>>,
}

impl KnownRemoteDesktopCertStore {
    pub fn in_memory() -> Self {
        Self {
            backing: Backing::Memory,
            revision: uuid::Uuid::new_v4(),
            records: HashMap::new(),
            listeners: Vec::new(),
        }
    }

    pub fn from_disk(path: PathBuf) -> Self {
        Self::load(Backing::File(path))
    }

    pub fn parse_json(raw: &str) -> Option<HashMap<String, KnownRemoteDesktopCertRecord>> {
        let val: serde_json::Value = serde_json::from_str(raw).ok()?;
        let obj = val.as_object()?;
        let mut out = HashMap::new();
        for (key, value) in obj {
            let Some((protocol, host, port)) = parse_remote_desktop_cert_key(key) else {
                continue;
            };
            if get_remote_desktop_cert_key(protocol, &host, port) != *key {
                continue;
            }
            let Some(rec) = value.as_object() else {
                continue;
            };
            let Some(trusted_at) = rec
                .get("trustedAt")
                .and_then(|v| v.as_u64())
                .filter(|&t| t > 0)
            else {
                continue;
            };
            let Some(raw_fp) = rec.get("fingerprintSha256").and_then(|v| v.as_str()) else {
                continue;
            };
            let normalized_fp = normalize_cert_fingerprint(raw_fp);
            if normalized_fp.is_empty() {
                continue;
            }
            let opt_str = |k: &str| {
                rec.get(k)
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
            };
            out.insert(
                key.clone(),
                KnownRemoteDesktopCertRecord {
                    fingerprint_sha256: normalized_fp,
                    subject: opt_str("subject"),
                    issuer: opt_str("issuer"),
                    valid_from: opt_str("validFrom"),
                    valid_to: opt_str("validTo"),
                    trusted_at,
                    last_seen_at: rec
                        .get("lastSeenAt")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0),
                },
            );
        }
        Some(out)
    }

    pub fn serialize_json(&self) -> String {
        let mut root = serde_json::Map::new();
        for (k, v) in &self.records {
            let mut m = serde_json::Map::new();
            m.insert(
                "fingerprintSha256".to_string(),
                serde_json::Value::String(v.fingerprint_sha256.clone()),
            );
            if let Some(s) = &v.subject {
                m.insert("subject".to_string(), serde_json::Value::String(s.clone()));
            }
            if let Some(s) = &v.issuer {
                m.insert("issuer".to_string(), serde_json::Value::String(s.clone()));
            }
            if let Some(s) = &v.valid_from {
                m.insert(
                    "validFrom".to_string(),
                    serde_json::Value::String(s.clone()),
                );
            }
            if let Some(s) = &v.valid_to {
                m.insert("validTo".to_string(), serde_json::Value::String(s.clone()));
            }
            m.insert(
                "trustedAt".to_string(),
                serde_json::Value::Number(v.trusted_at.into()),
            );
            m.insert(
                "lastSeenAt".to_string(),
                serde_json::Value::Number(v.last_seen_at.into()),
            );
            root.insert(k.clone(), serde_json::Value::Object(m));
        }
        serde_json::Value::Object(root).to_string()
    }

    fn persist_and_notify(&mut self) -> bool {
        if let Err(error) = self.backing.save(self.serialize_json()) {
            crate::chrome::overlays::toast_error(error, None);
            return false;
        }
        self.revision = uuid::Uuid::new_v4();
        for listener in &self.listeners { listener(); }
        true
    }

    pub fn subscribe(&mut self, listener: Arc<dyn Fn() + Send + Sync>) {
        self.listeners.push(listener);
    }

    pub fn get(
        &self,
        protocol: CertProtocol,
        host: &str,
        port: u16,
    ) -> Option<&KnownRemoteDesktopCertRecord> {
        let key = get_remote_desktop_cert_key(protocol, host, port);
        self.records.get(&key)
    }

    pub fn get_fingerprints(
        &self,
        protocol: CertProtocol,
        host: &str,
        port: u16,
    ) -> Vec<String> {
        self.get(protocol, host, port)
            .map(|r| vec![r.fingerprint_sha256.clone()])
            .unwrap_or_default()
    }

    pub fn verify(
        &self,
        protocol: CertProtocol,
        host: &str,
        port: u16,
        fingerprint_sha256: &str,
    ) -> RemoteDesktopCertVerificationResult {
        let normalized = normalize_cert_fingerprint(fingerprint_sha256);
        match self.get(protocol, host, port) {
            None => RemoteDesktopCertVerificationResult::FirstSeen,
            Some(existing) if !normalized.is_empty() && existing.fingerprint_sha256 == normalized => {
                RemoteDesktopCertVerificationResult::Trusted {
                    previous_fingerprint: existing.fingerprint_sha256.clone(),
                }
            }
            Some(existing) => RemoteDesktopCertVerificationResult::Changed {
                previous_fingerprint: existing.fingerprint_sha256.clone(),
            },
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn trust(
        &mut self,
        protocol: CertProtocol,
        host: &str,
        port: u16,
        fingerprint_sha256: &str,
        subject: Option<String>,
        issuer: Option<String>,
        valid_from: Option<String>,
        valid_to: Option<String>,
        now_ms: u64,
    ) -> Option<KnownRemoteDesktopCertRecord> {
        let normalized_fp = normalize_cert_fingerprint(fingerprint_sha256);
        if normalized_fp.is_empty() || now_ms == 0 || host.trim().is_empty() {
            return None;
        }
        let key = get_remote_desktop_cert_key(protocol, host, port);
        let prev = self.records.get(&key);
        let same_fp = prev.is_some_and(|p| p.fingerprint_sha256 == normalized_fp);
        let pick = |incoming: Option<String>, old: Option<&String>| {
            incoming
                .filter(|s| !s.is_empty())
                .or_else(|| if same_fp { old.cloned() } else { None })
        };
        let record = KnownRemoteDesktopCertRecord {
            fingerprint_sha256: normalized_fp,
            subject: pick(subject, prev.and_then(|p| p.subject.as_ref())),
            issuer: pick(issuer, prev.and_then(|p| p.issuer.as_ref())),
            valid_from: pick(valid_from, prev.and_then(|p| p.valid_from.as_ref())),
            valid_to: pick(valid_to, prev.and_then(|p| p.valid_to.as_ref())),
            trusted_at: if same_fp {
                prev.map(|p| p.trusted_at).unwrap_or(now_ms)
            } else {
                now_ms
            },
            last_seen_at: now_ms,
        };
        let previous = self.records.insert(key.clone(), record.clone());
        if !self.persist_and_notify() {
            match previous { Some(old)=>{self.records.insert(key, old);}, None=>{self.records.remove(&key);} }
            return None;
        }
        Some(record)
    }

    pub fn remove(&mut self, protocol: CertProtocol, host: &str, port: u16) -> bool {
        let key = get_remote_desktop_cert_key(protocol, host, port);
        self.remove_by_key(&key)
    }

    pub fn remove_by_key(&mut self, key: &str) -> bool {
        let Some(previous)=self.records.remove(key) else { return false; };
        if self.persist_and_notify() { true } else { self.records.insert(key.to_owned(),previous); false }
    }

    pub fn clear_all(&mut self) -> usize {
        let count = self.records.len();
        if count == 0 {
            return 0;
        }
        let previous=std::mem::take(&mut self.records);
        if self.persist_and_notify() { count } else { self.records=previous; 0 }
    }

    pub fn list(&self) -> Vec<KnownRemoteDesktopCertEntry> {
        let mut entries: Vec<KnownRemoteDesktopCertEntry> = self
            .records
            .iter()
            .filter_map(|(key, record)| {
                let (protocol, host, port) = parse_remote_desktop_cert_key(key)?;
                Some(KnownRemoteDesktopCertEntry {
                    key: key.clone(),
                    protocol,
                    host,
                    port,
                    record: record.clone(),
                })
            })
            .collect();
        entries.sort_by(|a, b| {
            b.record
                .trusted_at
                .cmp(&a.record.trusted_at)
                .then_with(|| a.host.cmp(&b.host))
        });
        entries
    }
}

static GLOBAL_KNOWN_CERTS: OnceLock<RwLock<KnownRemoteDesktopCertStore>> = OnceLock::new();

#[cfg(test)]
pub struct FixtureCertificateStore(pub RwLock<KnownRemoteDesktopCertStore>);
#[cfg(test)]
impl gpui_kit::Global for FixtureCertificateStore {}
pub fn app_known_certs(_cx:&gpui_kit::App)->&RwLock<KnownRemoteDesktopCertStore>{
    #[cfg(test)]
    if let Some(store)=_cx.try_global::<FixtureCertificateStore>() {return &store.0;}
    global_known_certs()
}

fn global_known_certs() -> &'static RwLock<KnownRemoteDesktopCertStore> {
    GLOBAL_KNOWN_CERTS.get_or_init(|| {
        #[cfg(test)]
        let store = KnownRemoteDesktopCertStore::in_memory();
        #[cfg(not(test))]
        let store = netcatty_domain::profile_directory::profile_directory()
            .map(|root| KnownRemoteDesktopCertStore::for_profile(&root))
            .unwrap_or_else(|| KnownRemoteDesktopCertStore::load(Backing::Unavailable));
        RwLock::new(store)
    })
}
