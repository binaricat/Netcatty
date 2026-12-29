use super::*;

/// Canonical `(host, port, key_type)` key matching OpenSSH `known_hosts` semantics.
pub fn normalize_known_host_key(hostname: &str, port: u16, key_type: &str) -> (String, u16, String) {
    let trimmed = hostname.trim().trim_start_matches('[').trim_end_matches(']');
    (
        trimmed.to_ascii_lowercase(),
        port,
        key_type.trim().to_ascii_lowercase(),
    )
}

/// Format an OpenSSH-style host identifier (`host` for port 22, `[host]:port` otherwise).
pub fn format_known_host_id(hostname: &str, port: u16) -> String {
    let canonical = hostname
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase();
    if port == 22 {
        canonical
    } else {
        format!("[{canonical}]:{port}")
    }
}

/// Normalize a hostname for host-key store matching (strip brackets, lowercase).
pub fn normalize_known_host_hostname(hostname: &str) -> String {
    hostname
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_ascii_lowercase()
}

/// Pluggable host key store so `app/` can back verification with `netcatty-domain`'s KnownHosts.
pub trait HostKeyStore: Send + Sync {
    fn lookup(&self, hostname: &str, port: u16, key_type: &str) -> Option<KnownHostRecord>;
    fn save(&self, record: KnownHostRecord);
    /// Conflicting local history cannot be trusted or treated as first contact.
    fn has_conflict(&self, _hostname: &str, _port: u16, _key_type: &str) -> bool {
        false
    }
    fn records_for_reuse(&self) -> Vec<KnownHostRecord> {
        Vec::new()
    }
    fn lookup_by_host_port(&self, hostname: &str, port: u16) -> Vec<KnownHostRecord> {
        let want_host = normalize_known_host_hostname(hostname);
        self.records_for_reuse()
            .into_iter()
            .filter(|r| normalize_known_host_hostname(&r.hostname) == want_host && r.port == port)
            .collect()
    }
}

/// 3-rule host key classification matching Electron `hostKeyVerifier.cjs::classifyHostKey`:
/// 1. Any record for `(host, port)` whose SHA-256 fingerprint matches -> `Trusted`
///    (fingerprint is ground truth; legacy/"unknown" key_type metadata is accepted).
/// 2. A record matching `(host, port, key_type)` with a different fingerprint -> `Changed`.
/// 3. Otherwise -> `Unknown` (including when the host has records for other algorithms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyClassification {
    Trusted(KnownHostRecord),
    Changed {
        record: KnownHostRecord,
        expected_fingerprint: String,
    },
    Unknown,
}

pub fn classify_host_key(
    candidates: &[KnownHostRecord],
    key_type: &str,
    fingerprint: &str,
) -> HostKeyClassification {
    let want_fp = system_known_hosts::normalize_fingerprint(fingerprint);
    if candidates.is_empty() || want_fp.is_empty() {
        return HostKeyClassification::Unknown;
    }

    let comparable: Vec<(&KnownHostRecord, String)> = candidates
        .iter()
        .filter_map(|record| {
            let fp = system_known_hosts::get_known_host_fingerprint(record);
            (!fp.is_empty()).then_some((record, fp))
        })
        .collect();

    if let Some((record, _)) = comparable.iter().find(|(_, fp)| *fp == want_fp) {
        return HostKeyClassification::Trusted((*record).clone());
    }

    let normalized_kt = key_type.trim();
    if !normalized_kt.is_empty() && !normalized_kt.eq_ignore_ascii_case("unknown") {
        if let Some((record, expected_fp)) = comparable
            .iter()
            .find(|(record, _)| record.key_type.trim().eq_ignore_ascii_case(normalized_kt))
        {
            return HostKeyClassification::Changed {
                record: (*record).clone(),
                expected_fingerprint: format!("SHA256:{expected_fp}"),
            };
        }
    }

    HostKeyClassification::Unknown
}

#[derive(Default)]
pub struct InMemoryHostKeyStore {
    pub(super) entries: RwLock<HashMap<(String, u16, String), KnownHostRecord>>,
}

impl InMemoryHostKeyStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl HostKeyStore for InMemoryHostKeyStore {
    fn lookup(&self, hostname: &str, port: u16, key_type: &str) -> Option<KnownHostRecord> {
        let key = normalize_known_host_key(hostname, port, key_type);
        self.entries.read().get(&key).cloned()
    }

    fn lookup_by_host_port(&self, hostname: &str, port: u16) -> Vec<KnownHostRecord> {
        let want_host = normalize_known_host_hostname(hostname);
        self.entries
            .read()
            .iter()
            .filter(|((h, p, _), _)| h == &want_host && *p == port)
            .map(|(_, record)| record.clone())
            .collect()
    }

    fn records_for_reuse(&self) -> Vec<KnownHostRecord> {
        self.entries.read().values().cloned().collect()
    }

    fn save(&self, record: KnownHostRecord) {
        let key = normalize_known_host_key(&record.hostname, record.port, &record.key_type);
        self.entries.write().insert(key, record);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum PinnedKeyValue {
    Legacy { key_type: String, fingerprint: String },
    RawBytes(Vec<u8>),
}

/// Session-pinned host key state ensuring SSH rekey checks verify synchronously
/// against the already-accepted server key or certificate raw wire bytes without
/// re-popping a UI dialog (#15 #5, SSH-07).
#[derive(Debug, Default)]
pub struct PinnedHostKey {
    pub(super) pinned: Mutex<Option<PinnedKeyValue>>,
}

impl PinnedHostKey {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `Some(true)` if the session already pinned this exact key (rekey pass),
    /// `Some(false)` if the server changed keys mid-session (rekey MITM reject),
    /// or `None` on initial handshake.
    pub fn check_rekey(&self, key_type: &str, fingerprint: &str) -> Option<bool> {
        let guard = self.pinned.lock();
        guard.as_ref().map(|pinned| match pinned {
            PinnedKeyValue::Legacy {
                key_type: kt,
                fingerprint: fp,
            } => kt == key_type && fp == fingerprint,
            PinnedKeyValue::RawBytes(_) => false,
        })
    }

    /// Verify rekey against exact pinned raw wire key/certificate bytes.
    pub fn check_rekey_raw(&self, raw_bytes: &[u8]) -> Option<bool> {
        let guard = self.pinned.lock();
        guard.as_ref().map(|pinned| match pinned {
            PinnedKeyValue::RawBytes(bytes) => bytes.as_slice() == raw_bytes,
            PinnedKeyValue::Legacy { .. } => false,
        })
    }

    pub fn pin(&self, key_type: String, fingerprint: String) {
        *self.pinned.lock() = Some(PinnedKeyValue::Legacy {
            key_type,
            fingerprint,
        });
    }

    pub fn pin_raw(&self, raw_bytes: Vec<u8>) {
        *self.pinned.lock() = Some(PinnedKeyValue::RawBytes(raw_bytes));
    }
}

// ---------------------------------------------------------------------------
// Algorithm Negotiation Builder (#15 #5)
// ---------------------------------------------------------------------------

/// Resolve complete, ordered replacement lists. An empty stored list uses defaults.
/// A nonempty list that this build cannot negotiate must never widen to defaults.
pub fn build_preferred_algorithms(
    legacy_algorithms: bool,
    skip_ecdsa_host_key: bool,
    overrides: Option<&HostAlgorithmOverrides>,
) -> Preferred {
    use crate::ssh_algorithms::Category;
    let empty = HostAlgorithmOverrides::default();
    let lists = overrides.unwrap_or(&empty);
    let list = |category: Category, explicit: &Option<Vec<String>>| -> Vec<String> {
        explicit
            .as_ref()
            .filter(|n| !n.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                category
                    .defaults(legacy_algorithms)
                    .map(str::to_owned)
                    .collect()
            })
    };
    let kex_list: Vec<_> = list(Category::Kex, &lists.kex)
        .iter()
        .filter_map(|s| parse_kex_name(s))
        .collect();

    let mut plain = Vec::new();
    let mut certificates = Vec::new();
    for name in list(Category::ServerHostKey, &lists.server_host_key) {
        if skip_ecdsa_host_key && name.starts_with("ecdsa-sha2-") {
            continue;
        }
        let cert = name.strip_suffix("-cert-v01@openssh.com");
        if let Ok(algorithm) = Algorithm::new(cert.unwrap_or(&name)) {
            if matches!(algorithm, Algorithm::Other(_)) {
                continue;
            }
            if cert.is_some() {
                certificates.push(algorithm);
            } else {
                plain.push(algorithm);
            }
        }
    }
    // ssh2 puts the two SHA2 MACs before SHA1-EtM in its explicit legacy list.
    let mut mac_names = list(Category::Hmac, &lists.hmac);
    if legacy_algorithms && lists.hmac.as_ref().is_none_or(Vec::is_empty) {
        if let Some(i) = mac_names
            .iter()
            .position(|s| s == "hmac-sha1-etm@openssh.com")
        {
            let name = mac_names.remove(i);
            mac_names.insert(4, name);
        }
    }
    Preferred {
        kex: Cow::Owned(kex_list),
        key: Cow::Owned(plain),
        host_key_certificates: Cow::Owned(certificates),
        cipher: Cow::Owned(
            list(Category::Cipher, &lists.cipher)
                .iter()
                .filter_map(|s| parse_cipher_name(s))
                .collect(),
        ),
        mac: Cow::Owned(mac_names.iter().filter_map(|s| parse_mac_name(s)).collect()),
        compression: Cow::Owned(
            list(Category::Compress, &lists.compress)
                .iter()
                .filter_map(|s| parse_compression_name(s))
                .collect(),
        ),
    }
}

/// Check the final lists after backend capability filtering and the ECDSA switch.
pub(super) fn checked_preferred(config: &SshConnectConfig) -> Result<Preferred, TransportError> {
    let prefs = build_preferred_algorithms(
        config.legacy_algorithms,
        config.skip_ecdsa_host_key,
        config.algorithms.as_ref(),
    );
    for (empty, category) in [
        (prefs.kex.is_empty(), "key exchange"),
        (
            prefs.key.is_empty() && prefs.host_key_certificates.is_empty(),
            "host key",
        ),
        (prefs.cipher.is_empty(), "cipher"),
        (prefs.mac.is_empty(), "MAC"),
        (prefs.compression.is_empty(), "compression"),
    ] {
        if empty {
            return Err(TransportError::Connect(format!(
                "No enabled SSH {category} algorithm is supported by this client. Check the host's SSH Algorithms settings."
            )));
        }
    }
    Ok(prefs)
}

pub(super) fn parse_kex_name(s: &str) -> Option<kex::Name> {
    if s != kex::MLKEM768X25519_SHA256.as_ref()
        && !crate::ssh_algorithms::Category::Kex
            .supported()
            .contains(&s)
    {
        return None;
    }
    kex::ALL_KEX_ALGORITHMS
        .iter()
        .find(|n| n.as_ref() == s)
        .map(|n| **n)
}

pub(super) fn parse_cipher_name(s: &str) -> Option<cipher::Name> {
    // Only user-selectable cipher names may be advertised; the backend also
    // exposes cleartext and test-only entries in ALL_CIPHERS.
    if !crate::ssh_algorithms::Category::Cipher
        .supported()
        .contains(&s)
    {
        return None;
    }
    cipher::ALL_CIPHERS
        .iter()
        .find(|n| n.as_ref() == s)
        .map(|n| **n)
}

pub(super) fn parse_mac_name(s: &str) -> Option<mac::Name> {
    if !crate::ssh_algorithms::Category::Hmac
        .supported()
        .contains(&s)
    {
        return None;
    }
    mac::ALL_MAC_ALGORITHMS
        .iter()
        .find(|n| n.as_ref() == s)
        .map(|n| **n)
}

pub(super) fn parse_compression_name(s: &str) -> Option<compression::Name> {
    compression::ALL_COMPRESSION_ALGORITHMS
        .iter()
        .find(|n| n.as_ref() == s)
        .map(|n| **n)
}

/// Translate low-level `russh` KEX / algorithm errors into actionable diagnostics (#15 #5).
pub fn diagnose_ssh_error(err: &russh::Error, legacy_enabled: bool) -> TransportError {
    if matches!(err, russh::Error::UnknownKey) {
        return TransportError::HostKeyRejected(err.to_string());
    }
    if let russh::Error::IO(io) = err {
        if io.kind() == io::ErrorKind::ConnectionReset {
            return TransportError::Connect("read ECONNRESET".into());
        }
    }
    let raw = err.to_string();
    let lower = raw.to_ascii_lowercase();
    if lower.contains("kex") || lower.contains("algorithm") || lower.contains("no common") {
        let hint = if !legacy_enabled {
            " Enable 'Legacy Algorithms' or configure explicit algorithm overrides for older/network devices."
        } else {
            " Verify custom algorithm overrides or try enabling 'Skip ECDSA Host Key'."
        };
        return TransportError::Connect(format!("SSH algorithm negotiation failed: {raw}.{hint}"));
    }
    if lower.contains("timeout") || lower.contains("inactivity") {
        return TransportError::Timeout(raw);
    }
    TransportError::Connect(raw)
}

// ---------------------------------------------------------------------------
// Auth Attempt Plan (#15 #10) & TOTP Auto-fill
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthStep {
    ConfiguredKey(usize),
    SavedPassword,
    KeyboardInteractive,
    SshAgent,
    DefaultDiskKey(String),
    InteractivePasswordPrompt,
}

/// Build an ordered authentication attempt plan.
///
/// Automatic mode follows `sshAuthHelper.cjs` `buildAuthHandler`: agent, then the
/// configured key, then a saved password, then discovered `~/.ssh/id_*` keys.
/// The saved password stays ahead of those default keys so a low `MaxAuthTries`
/// is not spent on unrelated files first (#4478). With MFA and no saved password,
/// keyboard-interactive is offered before the discovered keys for the same reason.
pub fn build_auth_attempt_plan(config: &SshConnectConfig) -> Vec<AuthStep> {
    plan_with_defaults(config, default_keys::discover)
}

mod default_keys;

pub(super) async fn session_auth_plan(config: &SshConnectConfig) -> Vec<AuthStep> {
    let defaults = if allow_default_keys(config) {
        tokio::task::spawn_blocking(default_keys::discover).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    plan_with_defaults(config, || defaults)
}

fn allow_default_keys(config: &SshConnectConfig) -> bool {
    config.auth_method == SshAuthMethod::Auto && !config.identities_only
}

fn plan_with_defaults(config: &SshConnectConfig, discover: impl FnOnce() -> Vec<String>) -> Vec<AuthStep> {
    let mut steps = Vec::new();
    let has_saved_pw = config.password.as_deref().is_some_and(|p| !p.is_empty());

    match config.auth_method {
        SshAuthMethod::Password => {
            if has_saved_pw {
                steps.push(AuthStep::SavedPassword);
            }
            steps.push(AuthStep::KeyboardInteractive);
            if !has_saved_pw {
                steps.push(AuthStep::InteractivePasswordPrompt);
            }
        }
        SshAuthMethod::Key | SshAuthMethod::Certificate => {
            // Give an opted-in agent a chance before prompting for the file passphrase.
            let agent_first = cfg!(target_os = "macos") && config.use_ssh_agent
                && config.auth_method == SshAuthMethod::Key
                && config.keys.iter().any(|key| key.private_key_path.is_some())
                && config.add_keys_to_agent == Some(true) && config.use_keychain == Some(true);
            if agent_first {
                steps.push(AuthStep::SshAgent);
            }
            for (idx,key) in config.keys.iter().enumerate() {
                if key.private_key_pem.is_some() || key.private_key_path.is_some() {
                    steps.push(AuthStep::ConfiguredKey(idx));
                }
            }
            if config.use_ssh_agent && !agent_first {
                steps.push(AuthStep::SshAgent);
            }
        }
        SshAuthMethod::Agent => {
            steps.push(AuthStep::SshAgent);
        }
        SshAuthMethod::KeyboardInteractive => {
            steps.push(AuthStep::KeyboardInteractive);
        }
        SshAuthMethod::Auto => {
            if config.requires_mfa && !has_saved_pw {
                steps.push(AuthStep::KeyboardInteractive);
            }
            if config.use_ssh_agent {
                steps.push(AuthStep::SshAgent);
            }
            for (idx, key) in config.keys.iter().enumerate() {
                if key.private_key_pem.is_some() || key.private_key_path.is_some() {
                    steps.push(AuthStep::ConfiguredKey(idx));
                }
            }
            if has_saved_pw {
                if config.requires_mfa {
                    steps.push(AuthStep::KeyboardInteractive);
                }
                steps.push(AuthStep::SavedPassword);
            }
            if allow_default_keys(config) {
                steps.extend(discover().into_iter().map(AuthStep::DefaultDiskKey));
            }
            // A saved password can still be needed through PAM. Some servers
            // only advertise keyboard-interactive, others allow it after rejection.
            if !steps.contains(&AuthStep::KeyboardInteractive) {
                steps.push(AuthStep::KeyboardInteractive);
            }
            if !has_saved_pw {
                steps.push(AuthStep::InteractivePasswordPrompt);
            }
        }
    }

    if config.requires_mfa && config.auth_method != SshAuthMethod::Auto {
        // Keep the first factor available on servers requiring key plus PAM.
        let position = if config.auth_method == SshAuthMethod::Auto && !has_saved_pw && config.keys.is_empty() {0} else {steps.iter().position(|s| matches!(s, AuthStep::SavedPassword | AuthStep::InteractivePasswordPrompt)).unwrap_or(steps.len())};
        steps.retain(|s| !matches!(s, AuthStep::KeyboardInteractive));
        steps.insert(position.min(steps.len()), AuthStep::KeyboardInteractive);
    }
    steps
}

/// Generate a current RFC 6238 TOTP code from an `otpauth://totp/...` URI or base32 secret.
pub fn generate_totp_code(secret_or_uri: &str) -> Result<String, TransportError> {
    let trimmed = secret_or_uri.trim();
    let totp = if trimmed.starts_with("otpauth://") {
        totp_rs::TOTP::from_url(trimmed)
            .map_err(|e| TransportError::Auth(format!("invalid TOTP URI: {e}")))?
    } else {
        let secret = totp_rs::Secret::Encoded(trimmed.replace(' ', "").to_ascii_uppercase())
            .to_bytes()
            .map_err(|e| TransportError::Auth(format!("invalid base32 TOTP secret: {e}")))?;
        totp_rs::TOTP::new(
            totp_rs::Algorithm::SHA1,
            6,
            1,
            30,
            secret,
            None,
            "netcatty".into(),
        )
        .map_err(|e| TransportError::Auth(format!("failed to construct TOTP: {e}")))?
    };

    totp.generate_current()
        .map_err(|e| TransportError::Auth(format!("TOTP generation failed: {e}")))
}

/// Detect whether a keyboard-interactive prompt is asking for a TOTP/OTP/2FA verification code.
pub fn is_totp_prompt(prompt: &str) -> bool {
    let lower = prompt.to_ascii_lowercase();
    lower.contains("verification code")
        || lower.contains("totp")
        || lower.contains("otp")
        || lower.contains("authenticator")
        || lower.contains("2fa")
        || lower.contains("two-factor")
        || lower.contains("one-time")
        || prompt.contains("验证码")
        || prompt.contains("动态码")
}

// ---------------------------------------------------------------------------
// russh Client Handler (HostKey Pinning, Disconnect Broadcast, Remote Forward)
// ---------------------------------------------------------------------------
