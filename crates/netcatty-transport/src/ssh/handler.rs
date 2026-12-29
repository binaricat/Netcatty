use super::*;

pub type ForwardedTcpipHandler = Arc<
    dyn Fn(Channel<Msg>, String, u32, String, u32) + Send + Sync,
>;

#[derive(Clone)]
pub(super) struct PeerDisconnect {
    pub(super) detail: String,
    pub(super) io_error: bool,
}

pub struct NetcattySshHandler {
    pub(super) diagnostics: diagnostics::Handshake,
    pub(super) peer_disconnect: watch::Sender<Option<PeerDisconnect>>,
    pub(super) auth_banner:Arc<RwLock<String>>,
    pub(super) peer_public_key:Arc<RwLock<String>>,
    pub(super) server_id: Arc<RwLock<String>>,
    pub(super) hostname: String,
    pub(super) port: u16,
    pub(super) username: String,
    pub(super) agent_forwarding: bool,
    pub(super) identity_agent: Option<String>,
    pub(super) policy: HostKeyPolicy,
    pub(super) host_key_store: Arc<dyn HostKeyStore>,
    pub(super) pinned_key: Arc<PinnedHostKey>,
    pub(super) events_tx: async_channel::Sender<TransportEvent>,
    pub(super) disconnect_tx: watch::Sender<bool>,
    pub(super) forwarded_handler: Arc<RwLock<HashMap<(String,u32),ForwardedTcpipHandler>>>,
    pub(super) x11_session: Arc<RwLock<Option<x11_forwarding::X11ForwardingSession>>>,
}

impl Handler for NetcattySshHandler {
    type Error = russh::Error;

    async fn auth_banner(&mut self,banner:&str,_session:&mut russh::client::Session)->Result<(),Self::Error>{
        *self.auth_banner.write()=banner.trim().to_owned();
        Ok(())
    }

    async fn kex_done(&mut self, _: Option<&[u8]>, names: &russh::Names, session: &mut client::Session) -> Result<(), Self::Error> {
        self.diagnostics.negotiated(names);
        *self.server_id.write()=String::from_utf8_lossy(session.remote_sshid()).into_owned();
        Ok(())
    }

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        // For OpenSSH host certificates (`*-cert-v01@openssh.com`), `.public_key()`
        // extracts the inner public key for SHA-256 fingerprint pinning (`11b2-232`),
        // while `key_type` and raw wire bytes preserve the presented certificate identity
        // for strict rekey verification (SSH-07).
        let pubkey = server_public_key.public_key();
        let fingerprint = pubkey.fingerprint(ssh_key::HashAlg::Sha256).to_string();
        let (key_type, openssh_str, raw_bytes) = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => {
                let openssh = key.to_openssh().unwrap_or_default();
                let raw = key
                    .to_bytes()
                    .unwrap_or_else(|_| openssh.as_bytes().to_vec());
                (key.algorithm().as_str().to_string(), openssh, raw)
            }
            PublicKeyOrCertificate::Certificate(cert) => {
                let openssh = cert.to_openssh().unwrap_or_default();
                let raw = cert
                    .to_bytes()
                    .unwrap_or_else(|_| openssh.as_bytes().to_vec());
                (cert.algorithm().as_str().to_string(), openssh, raw)
            }
        };
        if self.peer_public_key.read().is_empty() {
            *self.peer_public_key.write() = openssh_str.clone();
        }

        // When verification is disabled (`verifyHostKeys === false` -> `AcceptAll`),
        // bypass prompts and record the accepted key immediately (`11b2-079`).
        if self.policy == HostKeyPolicy::AcceptAll {
            self.pinned_key.pin_raw(raw_bytes);
            return Ok(true);
        }

        // Regression guard #15 (#3845) + SSH-07: synchronous rekey check against
        // exact session-pinned raw wire key/certificate bytes!
        if let Some(rekey_ok) = self.pinned_key.check_rekey_raw(&raw_bytes) {
            return Ok(rekey_ok);
        }

        // Honor `@revoked` markers in system `known_hosts` as hard rejections that
        // override any matching trusted entry (`11b1-106`, `11b1-133`, `11b1-137`).
        let system_check =
            system_known_hosts::check_system_known_hosts(&self.hostname, self.port, &fingerprint);
        if system_check == system_known_hosts::SystemKnownHostCheck::Revoked {
            return Ok(false);
        }

        let mut candidates = self
            .host_key_store
            .lookup_by_host_port(&self.hostname, self.port);
        if candidates.is_empty() {
            if let Some(exact) = self
                .host_key_store
                .lookup(&self.hostname, self.port, &key_type)
            {
                candidates.push(exact);
            }
        }

        let classification = classify_host_key(&candidates, &key_type, &fingerprint);
        // A text rendering of wire bytes is lossy. It can veto an otherwise
        // matching fingerprint, but must never establish trust by itself.
        let conflict = self.host_key_store.has_conflict(&self.hostname, self.port, &key_type)
            || matches!(&classification, HostKeyClassification::Trusted(pin)
                if pin.public_key_openssh.starts_with('\0')
                    && pin.public_key_openssh != String::from_utf8_lossy(&raw_bytes));
        let previous_fingerprint = match classification {
            // No single previous fingerprint is authoritative. Require an
            // explicit decision even if the system file lists this key.
            _ if conflict => None,
            HostKeyClassification::Trusted(_) => {
                self.pinned_key.pin_raw(raw_bytes);
                return Ok(true);
            }
            HostKeyClassification::Changed {
                expected_fingerprint,
                ..
            } => Some(expected_fingerprint),
            HostKeyClassification::Unknown => {
                if system_check == system_known_hosts::SystemKnownHostCheck::Trusted {
                    // Only consult system known_hosts when vault has no conflicting pin for
                    // this `(hostname, port, key_type)` (`11b1-104`, `11b1-105`, `11b1-133`).
                    self.pinned_key.pin_raw(raw_bytes);
                    return Ok(true);
                }
                None
            }
        };

        let decision = match self.policy {
            HostKeyPolicy::AcceptAll => HostKeyDecision::AcceptOnce,
            HostKeyPolicy::AcceptNew => {
                if conflict || previous_fingerprint.is_some() {
                    HostKeyDecision::Reject
                } else {
                    HostKeyDecision::AcceptAndSave
                }
            }
            HostKeyPolicy::Strict => HostKeyDecision::Reject,
            HostKeyPolicy::Prompt => {
                let (resp_tx, resp_rx) = async_channel::bounded(1);
                let prompt = AuthPrompt::HostKeyVerify {
                    hostname: self.hostname.clone(),
                    port: self.port,
                    key_type: key_type.clone(),
                    fingerprint_sha256: fingerprint.clone(),
                    disputed: conflict,
                    previous_fingerprint,
                    respond: resp_tx,
                };
                if self.events_tx.send(TransportEvent::Prompt(prompt)).await.is_err() {
                    HostKeyDecision::Reject
                } else {
                    resp_rx.recv().await.unwrap_or(HostKeyDecision::Reject)
                }
            }
        };

        match decision {
            HostKeyDecision::AcceptOnce => {
                self.pinned_key.pin_raw(raw_bytes);
                Ok(true)
            }
            HostKeyDecision::AcceptAndSave => {
                self.host_key_store.save(KnownHostRecord {
                    hostname: self.hostname.clone(),
                    port: self.port,
                    key_type: key_type.clone(),
                    fingerprint_sha256: fingerprint.clone(),
                    public_key_openssh: openssh_str,
                });
                self.pinned_key.pin_raw(raw_bytes);
                Ok(true)
            }
            HostKeyDecision::Reject => Ok(false),
        }
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        connected_address: &str,
        connected_port: u32,
        originator_address: &str,
        originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let handler = {
            let handlers=self.forwarded_handler.read();
            handlers.get(&(connected_address.to_owned(),connected_port)).cloned().or_else(||{
                let mut matches=handlers.iter().filter(|((_,port),_)|*port==connected_port);
                let (_,cb)=matches.next()?; matches.next().is_none().then(||cb.clone())
            })
        };
        if let Some(cb) = handler {
            reply.accept().await;
            cb(
                channel,
                connected_address.to_string(),
                connected_port,
                originator_address.to_string(),
                originator_port,
            );
        } else {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
        }
        Ok(())
    }

    async fn server_channel_open_x11(
        &mut self,
        channel: Channel<Msg>,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let session = self.x11_session.read().clone();
        if let Some(x11_session) = session {
            let events_tx = self.events_tx.clone();
            tokio::spawn(async move {
                if let Err(err) =
                    x11_forwarding::bridge_x11_channel(channel, reply, x11_session).await
                {
                    let msg = format!("\r\n{err}\r\n");
                    let _ = events_tx.try_send(TransportEvent::Output(Bytes::from(msg)));
                }
            });
        } else {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
        }
        Ok(())
    }

    async fn server_channel_open_agent_forward(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        if !self.agent_forwarding {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        }
        let Some(agent_path) = agent_socket::resolve(
            self.identity_agent.as_deref(),
            &self.hostname,
            self.port,
            &self.username,
            true,
        ).await else {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        };
        reply.accept().await;
        tokio::spawn(async move {
            let mut ssh_stream = channel.into_stream();
            #[cfg(unix)]
            {
                if let Ok(mut agent_stream) = tokio::net::UnixStream::connect(&agent_path).await {
                    let _ = tokio::io::copy_bidirectional(&mut ssh_stream, &mut agent_stream).await;
                }
            }
            #[cfg(windows)]
            {
                if let Ok(mut agent_stream) =
                    super::windows_agent::connect(&agent_path).await
                {
                    let _ = tokio::io::copy_bidirectional(&mut ssh_stream, &mut agent_stream).await;
                }
            }
            #[cfg(not(any(unix, windows)))]
            {
                let _ = (agent_path, ssh_stream);
            }
        });
        Ok(())
    }

    async fn disconnected(
        &mut self,
        reason: DisconnectReason<Self::Error>,
    ) -> Result<(), Self::Error> {
        let (message,io_error) = match &reason {
            DisconnectReason::ReceivedDisconnect(info) => (info.message.clone(),false),
            DisconnectReason::Error(error) => (error.to_string(),true),
        };
        self.diagnostics.disconnected(io_error);
        let detail = crate::script_runner::strip_ansi_codes(&message)
            .chars().filter(|ch| !ch.is_control()).take(512).collect();
        self.peer_disconnect.send_replace(Some(PeerDisconnect {detail,io_error}));
        let _ = self.disconnect_tx.send(true);
        let _ = self
            .events_tx
            .try_send(TransportEvent::Status(SessionStatus::Disconnected));
        match reason {
            DisconnectReason::ReceivedDisconnect(_) => Ok(()),
            DisconnectReason::Error(e) => Err(e),
        }
    }
}

// ---------------------------------------------------------------------------
// Authenticated SSH Connection (Shared Base for Terminal, SFTP & PortForward)
// ---------------------------------------------------------------------------

/// Holds one live channel in the process SSH pool until its owner finishes.
pub struct SshChannelLease {
    pub(super) id: String,
    pub(super) pool: pool::SshTransportPool<Arc<SshClientConnection>>,
    pub(super) runtime: tokio::runtime::Handle,
}

impl Drop for SshChannelLease {
    fn drop(&mut self) {
        // GPUI may release the last file session on its own thread.
        let _guard = self.runtime.enter();
        self.pool.return_transport(&self.id);
    }
}

/// Owns an authenticated `russh` session handle plus any outer ProxyJump hops so
/// dropping or closing the target tears down the entire jump chain cleanly (#15 #6).
pub struct SshClientConnection {
    pub(super) shell_sessions: RwLock<HashMap<String, Option<u32>>>,
    pub(super) opening_shell: tokio::sync::Mutex<()>,

    pub(super) peer_public_key:Arc<RwLock<String>>,
    pub(super) server_id: Arc<RwLock<String>>,
    pub(super) handle: Arc<Handle<NetcattySshHandler>>,
    pub(super) endpoint_fingerprint: String,
    // Capture the actual login and key-file digest once. Reading the old and
    // new configs again at reuse time would miss an in-place key rotation.
    pub(super) authenticated_endpoint: Option<pool::NormalizedEndpoint>,
    pub(super) single_channel_ssh: bool,
    pub(super) shell_trust_unchanged: bool,
    pub(super) registry_endpoint: Option<pool::NormalizedEndpoint>,
    pub(super) peer_endpoint: (String, u16, String),
    pub(super) peer_disconnect: watch::Receiver<Option<PeerDisconnect>>,
    pub(super) disconnect_rx: watch::Receiver<bool>,
    pub(super) disconnect_tx: watch::Sender<bool>,
    pub(super) invalidated: Arc<AtomicBool>,
    pub(super) abandoned_exec_opens: Arc<AtomicUsize>,
    pub(super) pool_registration: RwLock<Option<pool::ConnectionRegistration>>,
    pub(super) forwarded_handler: Arc<RwLock<HashMap<(String,u32),ForwardedTcpipHandler>>>,
    pub(super) x11_session: Arc<RwLock<Option<x11_forwarding::X11ForwardingSession>>>,
    /// Outer ProxyJump connections owned by this target connection; dropped when target closes.
    pub(super) _outer_hops: Vec<SshClientConnection>,
}

pub(super) fn decode_lsof_path(path: &str) -> Option<String> {
    let mut bytes = path.bytes().peekable();
    let mut decoded = Vec::new();
    while let Some(b) = bytes.next() {
        if b != b'\\' {
            decoded.push(b);
            continue;
        }
        let code = bytes.next()?;
        let value = match code {
            b'\\' => b'\\',
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'a' => 7,
            b'b' => 8,
            b'f' => 12,
            b'v' => 11,
            b'0'..=b'7' => {
                let mut value = u16::from(code - b'0');
                for _ in 0..2 {
                    if !bytes.peek().is_some_and(|b| matches!(b, b'0'..=b'7')) {
                        break;
                    }
                    value = value * 8 + u16::from(bytes.next()? - b'0');
                }
                u8::try_from(value).ok()?
            }
            _ => return None,
        };
        decoded.push(value);
    }
    String::from_utf8(decoded).ok()
}

pub(super) fn route_label(config: &SshConnectConfig, hop: u32, total: u32) -> String {
    if total > 1 {
        if let Some(label) = &config.vault_label {
            return label.clone();
        }
        if hop < total {
            return format_chain_hop_address(&config.hostname, config.port);
        }
    }
    config.hostname.clone()
}

/// Same banner exclusions as sshServerVendor.mjs and singleChannelSshBanner.shared.cjs.
pub(super) fn single_channel_software(banner: &str) -> bool {
    static TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)(?:^|[^a-z0-9])(?:bhostssh|term-sshd|cloudbility|cloudlinker|russh)(?:[^a-z0-9]|$)").unwrap()
    });
    TOKEN.is_match(banner)
}

pub(super) fn strip_ssh_banner_prefix(software_version: &str) -> &str {
    let trimmed = software_version.trim();
    for prefix_len in ["SSH-2.0-".len(), "SSH-1.99-".len()] {
        if let Some(prefix) = trimmed.get(..prefix_len) {
            if prefix.eq_ignore_ascii_case("ssh-2.0-") || prefix.eq_ignore_ascii_case("ssh-1.99-") {
                return &trimmed[prefix_len..];
            }
        }
    }
    trimmed
}

/// True when the SSH server identification banner matches Windows OpenSSH
/// (`components/terminal/runtime/terminalDistroDetection.ts:68`).
pub fn is_windows_ssh_banner(banner: &str) -> bool {
    static RE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)^(?:SSH-(?:2\.0|1\.99)-)?OpenSSH_for_Windows(?:_|$)")
            .expect("valid Windows SSH banner regex")
    });
    RE.is_match(banner.trim())
}

/// Parse the SSH server identification string (`SSH-<proto>-<software>`) and return
/// a normalized network-device vendor ID or `""` (`domain/sshServerVendor.mjs`).
pub fn detect_vendor_from_ssh_version(software_version: Option<&str>) -> &'static str {
    static RULES: std::sync::LazyLock<Vec<(regex::Regex, &'static str)>> =
        std::sync::LazyLock::new(|| {
            vec![
                (regex::Regex::new(r"(?i)^Cisco[-_]").unwrap(), "cisco"),
                (regex::Regex::new(r"(?i)^CiscoIOS_").unwrap(), "cisco"),
                (regex::Regex::new(r"^CISCO_WLC\b").unwrap(), "cisco"),
                (regex::Regex::new(r"^NetScreen\b").unwrap(), "juniper"),
                (regex::Regex::new(r"(?i)^HUAWEI[-_]").unwrap(), "huawei"),
                (regex::Regex::new(r"(?i)^VRP-").unwrap(), "huawei"),
                (regex::Regex::new(r"(?i)^H3C[-_\s]").unwrap(), "h3c"),
                (regex::Regex::new(r"(?i)^Comware-").unwrap(), "h3c"),
                (regex::Regex::new(r"(?i)^3Com\s*OS").unwrap(), "h3c"),
                (regex::Regex::new(r"(?i)^mpSSH_").unwrap(), "hpe"),
                (regex::Regex::new(r"^ROSSSH\b").unwrap(), "mikrotik"),
                (regex::Regex::new(r"(?i)^FortiSSH_").unwrap(), "fortinet"),
                (regex::Regex::new(r"(?i)^PaloAltoNetworks[_-]").unwrap(), "paloalto"),
                (regex::Regex::new(r"(?i)^Zyxel\s*SSH").unwrap(), "zyxel"),
                (regex::Regex::new(r"^RGOS_SSH\b").unwrap(), "ruijie"),
            ]
        });
    let software = strip_ssh_banner_prefix(software_version.unwrap_or(""));
    if software.is_empty() {
        return "";
    }
    if software == "-" {
        return "huawei";
    }
    for (pattern, vendor) in RULES.iter() {
        if pattern.is_match(software) {
            return vendor;
        }
    }
    ""
}

pub fn directory_probe_supported(banner: &str) -> bool {
    let software = strip_ssh_banner_prefix(banner);
    !software.is_empty()
        && !single_channel_software(software)
        && detect_vendor_from_ssh_version(Some(software)).is_empty()
}
