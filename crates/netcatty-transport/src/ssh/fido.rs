//! OpenSSH FIDO2 (`sk-ssh-ed25519@openssh.com`, `sk-ecdsa-sha2-nistp256@openssh.com`)
//! transport-layer detection, FIDO-aware SSH agent proxy with `FidoTouch`/cancel/timeout/`ClearPrompt`,
//! and owned `ssh-agent` + `SSH_ASKPASS` bridge for direct `sk-*` key handles.
//!
//! Mirrors Electron `2006ae15`:
//! - `electron/bridges/fidoPromptHandler.cjs` (`classifyAskpassPrompt`)
//! - `electron/bridges/fidoSignFlow.cjs` (`cancelledError`, error/timeout classification)
//! - `electron/bridges/sshAuthHelper.cjs` (`looksLikeSkOpenSshMaterial`)
//! - `electron/bridges/fidoAgentManager.cjs` (owned `ssh-agent` + `SSH_ASKPASS` lifecycle)

use std::sync::Arc;
use std::sync::LazyLock;
use std::time::Duration;

use base64::Engine as _;
use parking_lot::Mutex;
use regex::Regex;
use russh::client::Handle;
use russh::keys::agent::client::AgentClient;
use russh::keys::agent::AgentIdentity;
use russh::keys::ssh_key::{self, Algorithm};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream};
use uuid::Uuid;

use super::{agent_socket, NetcattySshHandler, NextAuthFactor};
use crate::types::{
    AuthPrompt, FidoPromptKind, SshConnectConfig, SshKeyMaterial, TransportError, TransportEvent,
};

pub const SK_SSH_ED25519: &str = "sk-ssh-ed25519@openssh.com";
pub const SK_ECDSA_NISTP256: &str = "sk-ecdsa-sha2-nistp256@openssh.com";

/// Default FIDO2 touch wait timeout (matches Electron `fidoPromptHandler.cjs` `REQUEST_TTL_MS = 3 min`).
pub const DEFAULT_FIDO_TOUCH_TIMEOUT: Duration = Duration::from_secs(180);

// RFC draft-miller-ssh-agent message numbers
const SSH_AGENT_FAILURE: u8 = 5;
const SSH_AGENTC_SIGN_REQUEST: u8 = 13;

/// Returns `true` for OpenSSH FIDO2/U2F security-key algorithms.
pub fn is_sk_algorithm(alg: &Algorithm) -> bool {
    matches!(alg, Algorithm::SkEd25519 | Algorithm::SkEcdsaSha2NistP256)
}

/// Returns `true` when an `ssh-agent` identity (public key or certificate) uses a FIDO2 `sk-*` key.
pub fn is_sk_identity(identity: &AgentIdentity) -> bool {
    match identity {
        AgentIdentity::PublicKey { key, .. } => is_sk_algorithm(&key.algorithm()),
        AgentIdentity::Certificate { certificate, .. } => {
            is_sk_algorithm(&certificate.public_key().algorithm())
        }
    }
}

/// Returns `true` when an OpenSSH public-key / certificate string or algorithm name identifies an `sk-*` key.
pub fn is_sk_public_key_str(text: &str) -> bool {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"sk-(?:ssh-ed25519|ecdsa-sha2-nistp256)(?:-cert-v0[01])?@openssh\.com")
            .expect("valid sk key regex")
    });
    RE.is_match(text)
}

/// Detect OpenSSH FIDO2 `sk-*` material in either public keys or private-key PEM handles.
///
/// Mirrors `looksLikeSkOpenSshMaterial` (`electron/bridges/sshAuthHelper.cjs:915-929`):
/// real `sk-*` private PEMs embed `sk-*-@openssh.com` inside the base64 body, so we decode
/// the OpenSSH PEM payload before checking.
pub fn is_sk_private_key_pem(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if is_sk_public_key_str(trimmed) {
        return true;
    }
    const BEGIN: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
    const END: &str = "-----END OPENSSH PRIVATE KEY-----";
    let Some(start) = trimmed.find(BEGIN) else {
        return false;
    };
    let rest = &trimmed[start + BEGIN.len()..];
    let Some(end) = rest.find(END) else {
        return false;
    };
    let b64: String = rest[..end]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&b64) else {
        return false;
    };
    let body = String::from_utf8_lossy(&decoded);
    body.contains(SK_SSH_ED25519) || body.contains(SK_ECDSA_NISTP256) || is_sk_public_key_str(&body)
}

/// Classify OpenSSH / `ssh-sk-helper` askpass prompt text into PIN vs Touch.
///
/// 1:1 port of `classifyAskpassPrompt` (`electron/bridges/fidoPromptHandler.cjs:139-151`).
pub fn classify_askpass_prompt(prompt: &str) -> FidoPromptKind {
    static PIN_FIRST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bpin\b|密码|密碼|口令").expect("valid pin regex"));
    static TOUCH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)confirm user presence|touch (?:your |the )?(?:security )?key|tap (?:your |the )?(?:security )?key|user presence|请触摸|請觸摸|请轻触",
        )
        .expect("valid touch regex")
    });
    let p = prompt.trim();
    // ssh-agent combines both requirements in one prompt for verify-required keys:
    // "Enter PIN and confirm user presence ...". It still expects a PIN on stdout.
    if PIN_FIRST.is_match(p) {
        return FidoPromptKind::Pin;
    }
    if TOUCH.is_match(p) {
        return FidoPromptKind::Touch;
    }
    FidoPromptKind::Pin
}

/// Structured error recorded by [`FidoAgentProxy`] during `sk-*` signing.
#[derive(Debug, Clone, thiserror::Error)]
pub enum FidoSignerError {
    #[error("Security key authentication cancelled.")]
    Cancelled,
    #[error(
        "Security key confirmation timed out. Check that your security key is connected and try again."
    )]
    Timeout,
    #[error("{0}")]
    AgentRefused(String),
    #[error("SSH agent signing failed: {0}")]
    AgentIo(String),
}

impl FidoSignerError {
    pub fn into_transport_error(self) -> TransportError {
        match self {
            Self::Cancelled => TransportError::Cancelled,
            Self::Timeout => TransportError::Timeout(self.to_string()),
            Self::AgentRefused(msg) => TransportError::Auth(msg),
            Self::AgentIo(msg) => TransportError::Auth(msg),
        }
    }

    /// Returns `true` when the underlying agent stream was closed/aborted and cannot be reused.
    pub fn desynchronized_agent(&self) -> bool {
        matches!(self, Self::Cancelled | Self::Timeout | Self::AgentIo(_))
    }
}

fn read_ssh_string<'a>(buf: &'a [u8]) -> Option<(&'a [u8], &'a [u8])> {
    if buf.len() < 4 {
        return None;
    }
    let len = u32::from_be_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
    if buf.len() < 4 + len {
        return None;
    }
    Some((&buf[4..4 + len], &buf[4 + len..]))
}

/// Inspect a raw `SSH_AGENTC_SIGN_REQUEST` payload (without the 4-byte length prefix)
/// and return `true` when the requested key blob is an OpenSSH FIDO2 `sk-*` key or certificate.
fn sign_request_is_sk(payload: &[u8]) -> bool {
    if payload.first() != Some(&SSH_AGENTC_SIGN_REQUEST) {
        return false;
    }
    let Some((key_blob, _)) = read_ssh_string(&payload[1..]) else {
        return false;
    };
    let Some((alg_bytes, _)) = read_ssh_string(key_blob) else {
        return false;
    };
    std::str::from_utf8(alg_bytes).is_ok_and(is_sk_public_key_str)
}

async fn read_agent_frame<R: AsyncRead + Unpin>(stream: &mut R) -> std::io::Result<Vec<u8>> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    // Cap agent frame size at 4 MiB to protect against malformed frames.
    if len == 0 || len > 4 * 1024 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("invalid SSH agent frame length: {len}"),
        ));
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).await?;
    Ok(payload)
}

async fn write_agent_frame<W: AsyncWrite + Unpin>(
    stream: &mut W,
    payload: &[u8],
) -> std::io::Result<()> {
    let len_buf = (payload.len() as u32).to_be_bytes();
    stream.write_all(&len_buf).await?;
    stream.write_all(payload).await?;
    stream.flush().await
}

fn format_touch_message(key_label: Option<&str>) -> String {
    match key_label.map(str::trim).filter(|s| !s.is_empty()) {
        Some(name) => format!("Touch your security key ({name}) to confirm your identity."),
        None => "Touch your security key to confirm your identity.".to_string(),
    }
}

/// In-process SSH agent stream proxy that wraps any real `ssh-agent` stream (`UnixStream` or
/// Windows named pipe) behind `AgentClient<DuplexStream>`.
///
/// - Standard non-`sk-*` keys pass through verbatim with zero prompts.
/// - FIDO2 `sk-*` `SSH_AGENTC_SIGN_REQUEST` frames emit `AuthPrompt::FidoTouch` only AFTER the
///   SSH server accepts the public-key offer (`SSH_MSG_USERAUTH_PK_OK`), support immediate user
///   cancellation and touch timeout, propagate clear FIDO error messages on agent refusal, and
///   guarantee `TransportEvent::ClearPrompt` dismissal on every exit path.
pub struct FidoAgentProxy {
    client: AgentClient<DuplexStream>,
    key_label: Arc<Mutex<Option<String>>>,
    last_error: Arc<Mutex<Option<FidoSignerError>>>,
    task: tokio::task::JoinHandle<()>,
}

impl FidoAgentProxy {
    pub fn new<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
        mut upstream: S,
        events_tx: async_channel::Sender<TransportEvent>,
        session_id: impl Into<String>,
        key_label: Option<String>,
        touch_timeout: Duration,
    ) -> Self {
        let (client_stream, mut proxy_stream) = tokio::io::duplex(64 * 1024);
        let shared_label = Arc::new(Mutex::new(key_label));
        let last_error = Arc::new(Mutex::new(None));
        let label_for_task = Arc::clone(&shared_label);
        let error_for_task = Arc::clone(&last_error);
        let session_id = session_id.into();

        let task = tokio::spawn(async move {
            loop {
                let Ok(req) = read_agent_frame(&mut proxy_stream).await else {
                    break;
                };
                if !sign_request_is_sk(&req) {
                    if write_agent_frame(&mut upstream, &req).await.is_err() {
                        break;
                    }
                    let Ok(resp) = read_agent_frame(&mut upstream).await else {
                        break;
                    };
                    if write_agent_frame(&mut proxy_stream, &resp).await.is_err() {
                        break;
                    }
                    continue;
                }

                // FIDO2 `sk-*` sign request: emit FidoTouch and race upstream reply vs cancel/timeout.
                let request_id = format!("fido-touch-{}", Uuid::new_v4());
                let (cancel_tx, cancel_rx) = async_channel::bounded::<()>(1);
                let message = {
                    let guard = label_for_task.lock();
                    format_touch_message(guard.as_deref())
                };
                let _ = events_tx
                    .send(TransportEvent::Prompt(AuthPrompt::FidoTouch {
                        request_id: request_id.clone(),
                        session_id: session_id.clone(),
                        message,
                        cancel: cancel_tx,
                    }))
                    .await;

                if let Err(err) = write_agent_frame(&mut upstream, &req).await {
                    *error_for_task.lock() = Some(FidoSignerError::AgentIo(err.to_string()));
                    let _ = events_tx
                        .send(TransportEvent::ClearPrompt { request_id })
                        .await;
                    break;
                }

                let wait_cancel = async {
                    if cancel_rx.recv().await.is_err() {
                        std::future::pending::<()>().await
                    }
                };
                let outcome = tokio::select! {
                    biased;
                    _ = wait_cancel => Err(FidoSignerError::Cancelled),
                    _ = tokio::time::sleep(touch_timeout) => Err(FidoSignerError::Timeout),
                    res = read_agent_frame(&mut upstream) => {
                        res.map_err(|err| FidoSignerError::AgentIo(err.to_string()))
                    }
                };

                let _ = events_tx
                    .send(TransportEvent::ClearPrompt { request_id })
                    .await;

                match outcome {
                    Ok(resp) => {
                        if resp.first() == Some(&SSH_AGENT_FAILURE) {
                            *error_for_task.lock() = Some(FidoSignerError::AgentRefused(
                                "Security key verification did not complete: SSH agent refused to sign (check that the matching security key is connected, unlocked with PIN if required, and touched)."
                                    .into(),
                            ));
                        }
                        if write_agent_frame(&mut proxy_stream, &resp).await.is_err() {
                            break;
                        }
                    }
                    Err(err) => {
                        *error_for_task.lock() = Some(err);
                        // Closing `proxy_stream` immediately wakes `russh`'s `AgentClient`
                        // and drops `upstream` so no orphaned in-flight sign response remains.
                        break;
                    }
                }
            }
        });

        Self {
            client: AgentClient::connect(client_stream),
            key_label: shared_label,
            last_error,
            task,
        }
    }

    pub fn set_key_label(&self, label: Option<String>) {
        *self.key_label.lock() = label;
    }

    pub fn client_mut(&mut self) -> &mut AgentClient<DuplexStream> {
        &mut self.client
    }

    pub fn take_error(&self) -> Option<FidoSignerError> {
        self.last_error.lock().take()
    }
}

impl Drop for FidoAgentProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Connect to the configured/default `ssh-agent` socket and wrap it in a [`FidoAgentProxy`].
#[cfg(any(unix, windows))]
pub(super) async fn connect_fido_agent_proxy(
    socket_path: &std::path::Path,
    events_tx: async_channel::Sender<TransportEvent>,
    session_id: impl Into<String>,
    key_label: Option<String>,
    touch_timeout: Duration,
) -> std::io::Result<FidoAgentProxy> {
    #[cfg(unix)]
    let stream = tokio::net::UnixStream::connect(socket_path).await?;
    #[cfg(windows)]
    let stream = super::windows_agent::connect(socket_path).await?;
    Ok(FidoAgentProxy::new(
        stream,
        events_tx,
        session_id,
        key_label,
        touch_timeout,
    ))
}

/// Authenticate a direct FIDO2 `sk-*` key handle (`SshKeyMaterial`) via:
/// 1. Existing `ssh-agent` (`identity_agent` / `SSH_AUTH_SOCK`) if the matching public key
///    or certificate is already loaded.
/// 2. Owned short-lived OpenSSH `ssh-agent` + `ssh-add` with `SSH_ASKPASS` PIN/touch bridge
///    (Unix, when `ssh-agent` and `ssh-add` are installed).
#[allow(clippy::too_many_arguments)]
pub(super) async fn try_auth_sk_key_material(
    handle: &mut Handle<NetcattySshHandler>,
    config: &SshConnectConfig,
    username: &str,
    key_mat: &SshKeyMaterial,
    pem_text: &str,
    public_key: &ssh_key::PublicKey,
    certificate: Option<ssh_key::Certificate>,
    events_tx: &async_channel::Sender<TransportEvent>,
    factor: &mut NextAuthFactor,
) -> Result<bool, TransportError> {
    let target_pub_blob = public_key
        .to_bytes()
        .map_err(|e| TransportError::Auth(format!("invalid FIDO2 public key: {e}")))?;
    let target_cert_blob = certificate.as_ref().and_then(|cert| cert.to_bytes().ok());

    // Path 1: Check whether the user's configured/default ssh-agent already holds this SK key.
    #[cfg(any(unix, windows))]
    if let Some(socket_path) = agent_socket::resolve(
        config.identity_agent.as_deref(),
        &config.hostname,
        config.port,
        username,
        false,
    ).await {
        if let Ok(mut proxy) = connect_fido_agent_proxy(
            &socket_path,
            events_tx.clone(),
            config.hostname.clone(),
            Some(key_mat.label.clone()),
            DEFAULT_FIDO_TOUCH_TIMEOUT,
        )
        .await
        {
            if let Ok(identities) = proxy.client_mut().request_identities().await {
                if let Some(matched) = identities.into_iter().find(|id| match id {
                    AgentIdentity::Certificate { certificate: c, .. } => {
                        target_cert_blob
                            .as_ref()
                            .is_some_and(|want| c.to_bytes().ok().as_ref() == Some(want))
                            || ssh_key::PublicKey::new(c.public_key().clone(), "")
                                .to_bytes()
                                .ok()
                                .is_some_and(|b| b == target_pub_blob)
                    }
                    AgentIdentity::PublicKey { key, .. } => {
                        key.to_bytes().ok().as_deref() == Some(target_pub_blob.as_slice())
                    }
                }) {
                    let res = match (&certificate, matched) {
                        (Some(cert), _) => {
                            handle
                                .authenticate_certificate_with(
                                    username,
                                    cert.clone(),
                                    None,
                                    proxy.client_mut(),
                                )
                                .await
                        }
                        (None, AgentIdentity::Certificate { certificate: c, .. }) => {
                            handle
                                .authenticate_certificate_with(username, c, None, proxy.client_mut())
                                .await
                        }
                        (None, AgentIdentity::PublicKey { key, .. }) => {
                            handle
                                .authenticate_publickey_with(username, key, None, proxy.client_mut())
                                .await
                        }
                    };
                    if let Some(fido_err) = proxy.take_error() {
                        return Err(fido_err.into_transport_error());
                    }
                    return match res {
                        Ok(auth_res) => Ok(factor.observe(&auth_res)),
                        Err(err) => Err(TransportError::Auth(format!(
                            "Security key authentication failed: {err}"
                        ))),
                    };
                }
            }
        }
    }

    // Path 2: Spawn a short-lived private `ssh-agent` + `SSH_ASKPASS` IPC bridge,
    // load the SK key handle with `ssh-add`, and sign via `FidoAgentProxy`.
    #[cfg(any(unix,windows))]
    {
        owned_agent::auth_sk_key_via_owned_agent(
            handle,
            config,
            username,
            key_mat,
            pem_text,
            public_key,
            certificate,
            events_tx,
            factor,
        )
        .await
    }

    #[cfg(not(any(unix,windows)))]
    {
        let _ = (
            handle,
            config,
            username,
            key_mat,
            pem_text,
            public_key,
            certificate,
            events_tx,
            factor,
        );
        Err(TransportError::Auth(
            "FIDO2 security key is not loaded in the SSH agent. Load the key into your SSH agent (ssh-add) and try again."
                .into(),
        ))
    }
}

#[cfg(any(unix,windows))]
#[path = "fido_askpass.rs"]
mod askpass;
#[cfg(unix)]
pub use askpass::{FidoAskpassServer, MAX_UNIX_SOCKET_PATH_BYTES};
#[cfg(windows)]
#[path = "fido_windows.rs"]
mod owned_agent;
#[cfg(windows)]
pub use owned_agent::run_fido_helper;

#[cfg(any(unix,windows))]
fn staged_key_text(text: &str) -> zeroize::Zeroizing<String> {
    let mut key = zeroize::Zeroizing::new(text.trim_end().replace("\r\n", "\n"));
    key.push('\n');
    key
}

#[cfg(unix)]
mod owned_agent {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Stdio;

    use tokio::process::{Child, Command};

    use super::*;

    struct OwnedAgentGuard {
        child: Child,
        askpass: FidoAskpassServer,
    }

    impl Drop for OwnedAgentGuard {
        fn drop(&mut self) {
            self.askpass.cancel();
            let _ = self.child.start_kill();
        }
    }

    fn resolve_openssh_binary(name: &str) -> String {
        if let Ok(path) = std::env::var("NETCATTY_SSH_AGENT_PATH") {
            let path = path.trim();
            if !path.is_empty() {
                if name == "ssh-agent" {
                    return path.to_owned();
                }
                let sibling = std::path::Path::new(path).with_file_name(name);
                if sibling.is_file() {
                    return sibling.to_string_lossy().into_owned();
                }
            }
        }
        #[cfg(target_os = "macos")]
        {
            for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"] {
                let candidate = format!("{dir}/{name}");
                if std::path::Path::new(&candidate).exists() {
                    return candidate;
                }
            }
        }
        name.to_string()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn auth_sk_key_via_owned_agent(
        handle: &mut Handle<NetcattySshHandler>,
        config: &SshConnectConfig,
        username: &str,
        key_mat: &SshKeyMaterial,
        pem_text: &str,
        public_key: &ssh_key::PublicKey,
        certificate: Option<ssh_key::Certificate>,
        events_tx: &async_channel::Sender<TransportEvent>,
        factor: &mut NextAuthFactor,
    ) -> Result<bool, TransportError> {
        let askpass = FidoAskpassServer::start(
            events_tx.clone(),
            config.hostname.clone(),
            key_mat.label.clone(),
        )?;
        let agent_sock = askpass.dir().join("agent.sock");

        let ssh_agent_bin = resolve_openssh_binary("ssh-agent");
        let mut agent_cmd = Command::new(&ssh_agent_bin);
        agent_cmd
            .arg("-D")
            .arg("-a")
            .arg(&agent_sock)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        askpass.apply_tokio_env(&mut agent_cmd);
        let child = agent_cmd.spawn().map_err(|e| {
            TransportError::Auth(format!(
                "FIDO2 security key requires OpenSSH ssh-agent ({ssh_agent_bin}): {e}"
            ))
        })?;

        let guard = OwnedAgentGuard { child, askpass };

        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while !agent_sock.exists() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        if !agent_sock.exists() {
            return Err(TransportError::Auth(
                "Owned FIDO2 ssh-agent failed to start.".into(),
            ));
        }

        let key_path = guard.askpass.dir().join("id_sk");
        std::fs::write(&key_path, staged_key_text(pem_text).as_bytes())
            .map_err(|e| TransportError::Auth(format!("failed to stage FIDO2 key handle: {e}")))?;
        std::fs::set_permissions(&key_path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| TransportError::Auth(format!("failed to secure FIDO2 key handle: {e}")))?;
        let cert_path = if let Some(ref cert_text) = key_mat.certificate_openssh {
            let p = guard.askpass.dir().join("id_sk-cert.pub");
            let _ = std::fs::write(&p, cert_text);
            Some(p)
        } else {
            None
        };

        let ssh_add_bin = resolve_openssh_binary("ssh-add");
        let mut add_cmd = Command::new(&ssh_add_bin);
        add_cmd
            .arg(&key_path)
            .env("SSH_AUTH_SOCK", &agent_sock)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        guard.askpass.apply_tokio_env(&mut add_cmd);
        let add_output = add_cmd.output().await;

        let _ = std::fs::remove_file(&key_path);
        if let Some(p) = cert_path {
            let _ = std::fs::remove_file(p);
        }

        let add_output = add_output.map_err(|e| {
            TransportError::Auth(format!(
                "Failed to load FIDO2 key into ssh-agent ({ssh_add_bin}): {e}"
            ))
        })?;
        if !add_output.status.success() {
            let stderr = String::from_utf8_lossy(&add_output.stderr)
                .trim()
                .to_string();
            return Err(TransportError::Auth(if stderr.is_empty() {
                "Failed to load FIDO2 security key handle into ssh-agent.".into()
            } else {
                format!("Failed to load FIDO2 security key handle: {stderr}")
            }));
        }

        let mut proxy = connect_fido_agent_proxy(
            &agent_sock,
            events_tx.clone(),
            config.hostname.clone(),
            Some(key_mat.label.clone()),
            DEFAULT_FIDO_TOUCH_TIMEOUT,
        )
        .await
        .map_err(|e| {
            TransportError::Auth(format!("Failed to connect to owned FIDO2 ssh-agent: {e}"))
        })?;

        let res = if let Some(cert) = certificate {
            handle
                .authenticate_certificate_with(username, cert, None, proxy.client_mut())
                .await
        } else {
            handle
                .authenticate_publickey_with(username, public_key.clone(), None, proxy.client_mut())
                .await
        };

        if let Some(fido_err) = proxy.take_error() {
            return Err(fido_err.into_transport_error());
        }
        match res {
            Ok(auth_res) => Ok(factor.observe(&auth_res)),
            Err(err) => Err(TransportError::Auth(format!(
                "Security key authentication failed: {err}"
            ))),
        }
    }
}

#[cfg(test)]
#[path = "fido_tests.rs"]
mod tests;
